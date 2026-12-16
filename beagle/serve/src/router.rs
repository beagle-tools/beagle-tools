//! Request → response: method check, authentication, then the endpoint.
//!
//! Pure apart from the stores the endpoints read (and `devices.json`,
//! which the device API writes), so it is tested without sockets.

use std::sync::Arc;

use time::OffsetDateTime;

use crate::api;
use crate::auth::Token;
use crate::conn::Connections;
use crate::features::{Features, Switcher};
use crate::http::{Method, Request, Response};
use crate::machine::Machine;
use crate::push::devices::DeviceStore;
use crate::push::SharedSender;
use crate::stores::Stores;

/// Everything a request needs: the token it must carry, the stores, the
/// registered phones, and which Mac this is.
#[derive(Debug)]
pub struct Ctx {
    token: Token,
    stores: Stores,
    devices: Option<Arc<DeviceStore>>,
    push: Option<SharedSender>,
    conns: Option<Connections>,
    server_mode: Option<api::server_mode::Reader>,
    server_mode_extend: Option<api::server_mode::Extender>,
    features: Arc<Features>,
    switcher: Option<Switcher>,
    machine: Option<Arc<Machine>>,
}

impl Ctx {
    /// A context accepting `token`, serving `stores`, with no device store
    /// (the device API answers `500` until [`Ctx::with_devices`]).
    #[must_use]
    pub fn new(token: Token, stores: Stores) -> Self {
        Self {
            token,
            stores,
            devices: None,
            push: None,
            conns: None,
            server_mode: None,
            server_mode_extend: None,
            features: Arc::new(Features::all_on()),
            switcher: None,
            machine: None,
        }
    }

    /// The same context, keeping phones in `devices`.
    #[must_use]
    pub fn with_devices(mut self, devices: Arc<DeviceStore>) -> Self {
        self.devices = Some(devices);
        self
    }

    /// The same context, sending test pushes through `push`.
    #[must_use]
    pub fn with_push(mut self, push: SharedSender) -> Self {
        self.push = Some(push);
        self
    }

    /// The same context, reporting the open connections in `/v1/health`.
    #[must_use]
    pub fn with_connections(mut self, conns: Connections) -> Self {
        self.conns = Some(conns);
        self
    }

    /// The same context, answering `/v1/server-mode` through `reader`.
    #[must_use]
    pub fn with_server_mode(mut self, reader: api::server_mode::Reader) -> Self {
        self.server_mode = Some(reader);
        self
    }

    /// The same context, answering `POST /v1/server-mode/extend` through
    /// `extender`.
    #[must_use]
    pub fn with_server_mode_extend(mut self, extender: api::server_mode::Extender) -> Self {
        self.server_mode_extend = Some(extender);
        self
    }

    /// The same context, reading which tools are on from `features`
    /// (without it, every tool is on).
    #[must_use]
    pub fn with_features(mut self, features: Arc<Features>) -> Self {
        self.features = features;
        self
    }

    /// The same context, answering `PUT /v1/features/{tool}` through
    /// `switcher`.
    #[must_use]
    pub fn with_switcher(mut self, switcher: Switcher) -> Self {
        self.switcher = Some(switcher);
        self
    }

    /// The same context, naming this Mac as `machine` in `/v1/version`
    /// (without it, `machine` is left out).
    #[must_use]
    pub fn with_machine(mut self, machine: Arc<Machine>) -> Self {
        self.machine = Some(machine);
        self
    }
}

/// Answers one request.
///
/// Order matters: the method is checked first, then `/v1/health` is
/// answered without a token, then everything else needs the token, so an
/// unauthenticated caller learns nothing about which paths exist. Only
/// `/v1/devices/…`, `POST /v1/server-mode/extend` and `PUT
/// /v1/features/{tool}` take methods that write. A tool turned off in
/// `features.toml` answers `404 feature_off` on every route under its
/// prefix; core routes (health, version, server-mode, devices, features)
/// always answer.
#[must_use]
pub fn handle(ctx: &Ctx, req: &Request) -> Response {
    if let Method::Other(method) = &req.method {
        return Response::error(
            405,
            "method_not_allowed",
            format!("{method} is not supported (GET, HEAD; PUT, DELETE, POST on /v1/devices; POST on /v1/server-mode/extend; PUT on /v1/features/{{tool}})"),
        );
    }
    let segments: Vec<&str> = req
        .path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    let writes = matches!(req.method, Method::Put | Method::Delete | Method::Post);
    let devices = segments.get(1) == Some(&"devices") && segments.first() == Some(&"v1");
    let extend = segments == ["v1", "server-mode", "extend"];
    if extend && req.method != Method::Post {
        return only(&req.method, "/v1/server-mode/extend", "POST");
    }
    let switch = matches!(segments.as_slice(), ["v1", "features", _]);
    if switch && req.method != Method::Put {
        return only(&req.method, "/v1/features/{tool}", "PUT");
    }
    if writes && !devices && !extend && !switch {
        return Response::error(
            405,
            "method_not_allowed",
            format!(
                "{} is not supported here: this endpoint is read-only (GET, HEAD)",
                req.method.as_str()
            ),
        );
    }
    if segments == ["v1", "health"] {
        return Response::ok(api::health(ctx.conns.as_ref()));
    }
    if !ctx.token.authorizes(req.authorization.as_deref()) {
        return Response::error(
            401,
            "unauthorized",
            "missing or wrong bearer token: pair again with `beagle serve pair`",
        );
    }
    if let Some(off) = switched_off(ctx, &segments) {
        return off;
    }
    let result = match segments.as_slice() {
        ["v1", "version"] => Ok(api::version(ctx.machine.as_deref())),
        ["v1", "features"] => api::features::get(&ctx.features.switches()),
        ["v1", "features", tool] => api::features::put(ctx.switcher.as_ref(), tool, req),
        ["v1", "server-mode"] => {
            api::server_mode::get(ctx.server_mode, OffsetDateTime::now_utc().unix_timestamp())
        }
        ["v1", "server-mode", "extend"] => api::server_mode::extend(
            ctx.server_mode_extend,
            req,
            OffsetDateTime::now_utc().unix_timestamp(),
        ),
        ["v1", rest @ ..] if devices => {
            let Some(store) = &ctx.devices else {
                return api::ApiError::internal("no device store").into();
            };
            let switches = ctx.features.switches();
            return api::devices::route(store, ctx.push.as_ref(), &switches, rest, req)
                .unwrap_or_else(Into::into);
        }
        ["v1", "scout", rest @ ..] => api::root("scout", &ctx.stores.scout)
            .and_then(|root| api::scout::route(root, rest, req)),
        ["v1", "rca", rest @ ..] => {
            api::root("rca", &ctx.stores.rca).and_then(|root| api::rca::route(root, rest, req))
        }
        ["v1", "recap", rest @ ..] => api::root("recap", &ctx.stores.recap)
            .and_then(|root| api::recap::route(root, rest, req)),
        ["v1", "standup", rest @ ..] => api::root("standup", &ctx.stores.standup)
            .and_then(|root| api::standup::route(root, rest, req)),
        ["v1", "rex", rest @ ..] => {
            api::root("rex", &ctx.stores.rex).and_then(|dir| api::rex::route(dir, rest, req))
        }
        ["v1", "tandem", rest @ ..] => {
            api::root("tandem", &ctx.stores.tandem).and_then(|db| api::tandem::route(db, rest, req))
        }
        ["v1", "agent", rest @ ..] => api::root("agent", &ctx.stores.agent).and_then(|state| {
            let dirs = api::agent::Dirs {
                state,
                investigations: ctx.stores.agent_investigations.as_deref(),
            };
            api::agent::route(&dirs, rest, req)
        }),
        ["v1", "sandbox", rest @ ..] => api::root("sandbox", &ctx.stores.sandbox)
            .and_then(|home| api::sandbox::route(home, rest, req)),
        _ => Err(api::ApiError::not_found(format!(
            "no endpoint {}",
            req.path
        ))),
    };
    match result {
        Ok(body) => Response::ok(body),
        Err(e) => e.into(),
    }
}

/// `404 feature_off` when `segments` are under a tool turned off in
/// `features.toml` (`/v1/rca/…` while rca is off); `None` otherwise, and
/// always for core routes.
fn switched_off(ctx: &Ctx, segments: &[&str]) -> Option<Response> {
    let ["v1", prefix, ..] = segments else {
        return None;
    };
    let feature = beagle_utils::features::find(prefix).filter(|f| !f.core)?;
    (!ctx.features.is_on(feature.id)).then(|| crate::features::off_error(feature.id).into())
}

/// `405` for `path`, which takes only `allow`, with anything else.
fn only(method: &Method, path: &str, allow: &'static str) -> Response {
    let mut response = Response::error(
        405,
        "method_not_allowed",
        format!(
            "{} is not supported here: {path} takes {allow} only",
            method.as_str()
        ),
    );
    response.headers.retain(|(name, _)| *name != "Allow");
    response.headers.push(("Allow", allow.to_owned()));
    response
}

#[cfg(test)]
#[path = "tests/router.rs"]
pub(crate) mod tests;
