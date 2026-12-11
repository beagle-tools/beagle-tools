# AWS setup: the sandbox's read-only identity

One time, in your **personal** AWS account only, never a work or employer
account. About five commands. Afterwards a plan with an `AWS:` line in
`## May` gets 1-hour read-only keys; every other plan gets no AWS access.

Already logged in to AWS SSO on the Mac? A plan can use that login instead,
with no setup here: see [SSO mode](#sso-mode-use-the-macs-current-aws-login).

```text
 your personal profile ──(once)──▶ CloudFormation stack beagle-sandbox-readonly
                                     ├─ IAM user beagle-sandbox-assumer  (can only assume the role)
                                     └─ IAM role beagle-sandbox-readonly (ReadOnlyAccess + denies, 1 h max)

 aws iam create-access-key ──pipe──▶ beagle sandbox auth set-aws ──▶ Keychain
 runner: Keychain key ──sts assume-role (session sandbox-<id>)──▶ temp keys ──▶ the agent
```

You need the AWS CLI v2 (`brew install awscli`) and a CLI profile for your
personal account that may create IAM users and roles. Below it is
`<your-personal-profile>`; replace it in every command.

## 1. Check you are in the personal account

```sh
aws sts get-caller-identity --profile <your-personal-profile>
```

The `Account` it prints must be your personal one. If it isn't, stop.

## 2. Deploy the stack

From the repo root:

```sh
aws cloudformation deploy \
  --profile <your-personal-profile> \
  --region us-east-1 \
  --stack-name beagle-sandbox-readonly \
  --template-file sandbox/deploy/aws/readonly-role.yaml \
  --capabilities CAPABILITY_NAMED_IAM
```

IAM is global, so the region only decides where the stack record lives.
The template has no account IDs; every ARN is built from
`${AWS::AccountId}` and `${AWS::Partition}` at deploy time.

## 3. Create the assumer's key and store it in the Keychain

```sh
aws iam create-access-key \
  --profile <your-personal-profile> \
  --user-name beagle-sandbox-assumer \
  --output json \
  | beagle sandbox auth set-aws
beagle sandbox auth status
```

The key goes straight from AWS into the Keychain (service
`beagle-sandbox.aws-assumer-key.v2`) and is never printed. `set-aws` refuses
a key that belongs to any other IAM user, and a temporary (`ASIA…`) key.
To rotate: create a second key the same way, then delete the old one with
`aws iam delete-access-key --user-name beagle-sandbox-assumer
--access-key-id <old-key-id> --profile <your-personal-profile>`.

## 4. Verify, as the sandbox

`beagle sandbox auth aws <args…>` assumes the role exactly as a run does
(session `sandbox-auth-check`, keys from the Keychain, every profile file
`/dev/null`) and runs one `aws` command with only the temporary keys. A
new key can take a few seconds to work; retry once if the first call says
`InvalidClientTokenId`.

```sh
beagle sandbox auth aws s3 ls                                      # works: lists your buckets
beagle sandbox auth aws s3 mb s3://beagle-sandbox-write-check-$RANDOM # AccessDenied
beagle sandbox auth aws ssm get-parameter --name /beagle-sandbox/none # AccessDenied … explicit deny
beagle sandbox auth aws sts get-caller-identity                    # assumed-role/beagle-sandbox-readonly/sandbox-auth-check
```

The third one proves the deny policy itself is live: `ReadOnlyAccess`
allows `ssm:GetParameter`, so only the explicit deny can refuse it (without
the deny it would say `ParameterNotFound`).

## Giving a plan AWS

```markdown
## May

- AWS: s3, ec2, logs in us-east-1
- AWS: s3-objects in us-east-1     (only if it must read object contents)
```

Words are CLI service names, regions, and `s3-objects`. `plan check`
refuses a line with no service, no region, or a service the role denies
(`iam`, `organizations`, `account`, `sso`, `identitystore`). The proxy then
allows `sts.<region>.amazonaws.com` and each service's endpoint in each
region (`.s3.<region>.amazonaws.com` for buckets,
`monitoring.<region>…` for `cloudwatch`).

## SSO mode: use the Mac's current AWS login

Instead of the role above, a plan can take its keys from an AWS SSO (IAM
Identity Center) login you already have on the Mac. No stack, no assumer
key. Name the profile on the plan's `AWS:` line:

```markdown
## May

- AWS: s3, logs in us-east-1 via profile <your-sso-profile>
```

```text
 aws sso login --profile <your-sso-profile>     (you, in a browser, as usual)
 runner, on the Mac: aws configure export-credentials --profile <your-sso-profile> --format process
   (environment cleared: only your AWS config file and the SSO cache are read;
    no shared credentials file, no instance metadata, no other profile)
     └─▶ short-term keys (key id, secret, session token, expiry) ──▶ the agent,
         exactly like the role's keys: `--env NAME`, values only in podman's environment
```

- **The profile is always named.** There is no "whatever is default" mode:
  without `via profile` the plan uses the role.
- **Not logged in, or the login expired:** `run` and `resume` refuse to
  start with `blocked_auth` (exit 10) and the hint
  `aws sso login --profile <your-sso-profile>`. Plans without an `AWS:`
  line never touch AWS and start either way.
- **Expiry mid-run:** before each round the runner exports the keys again
  when they have under 15 minutes left (the CLI renews them from your SSO
  login). If the login itself has expired, the run stops `blocked_auth`;
  log in again and `beagle sandbox resume <id>`.
- **Long-term keys are refused.** A profile that yields keys without a
  session token or expiry (a static access key) is not SSO; use the role
  for that account instead.
- **Check it by hand**, exactly as a run would:

  ```sh
  beagle sandbox auth aws --profile <your-sso-profile> sts get-caller-identity
  beagle sandbox auth aws --profile <your-sso-profile> --region us-west-2 s3 ls
  ```

  `beagle sandbox auth status` and `doctor` say whether the AWS CLI v2 is
  installed; SSO mode needs it.

**What the agent can do is up to the profile.** AWS can't narrow SSO keys
after the fact (there is no session policy on exported keys), so the agent
gets **everything that profile's permission set allows**, for as long as
the keys live. Use a profile whose permission set is read-only (for
example one built on `ReadOnlyAccess`, named something like
`example-readonly`), never an admin or power-user one. Two limits still
hold: the proxy reaches only the services and regions on the plan's `AWS:`
line, and the policy hook refuses `aws … create/delete/put/update`-style
commands. Neither is a substitute for a read-only permission set. The
role's denies below (secret values, S3 object reads, new credentials) do
not apply in SSO mode, which is why `s3-objects` is refused with
`via profile`: write `s3`.

## What the role can and can't do

The role has the AWS-managed `ReadOnlyAccess` policy, which already grants
no writes. Every deny below is explicit, so it wins over any allow, now and
if AWS ever adds something to `ReadOnlyAccess`.

| Denied | Why |
|---|---|
| `*:Create*`, `*:Delete*`, `*:Put*`, `*:Update*`, `*:Modify*`, `*:Attach*`, `*:Detach*`, `*:Terminate*`, `*:Run*`, `*:Start*`, `*:Stop*` | The write and lifecycle verbs. `Start*`/`Stop*` also cost `logs:StartQuery` (Logs Insights) and `athena:StartQueryExecution`; both spend money and write results, so they stay off. |
| `*:Reboot*`, `*:Restore*`, `*:Copy*`, `*:Import*`, `*:Upload*`, `*:Tag*`, `*:Untag*`, `*:Set*`, `*:Add*`, `*:Remove*`, `*:Associate*`, `*:Disassociate*`, `*:Enable*`, `*:Disable*`, `*:Register*`, `*:Deregister*`, `*:Authorize*`, `*:Revoke*`, `*:Cancel*`, `*:Reset*`, `*:Replace*`, `*:Purge*` | The other mutating verbs the first list misses. None is a read. |
| `*:Invoke*`, `*:Send*`, `*:Publish*`, `*:Execute*` | Calling code or sending messages (Lambda, API Gateway, SQS, SNS, SES, SSM Run Command) is acting, not reading. |
| `sqs:ReceiveMessage` | It is in `ReadOnlyAccess`, but receiving hides the message from its real consumer. |
| `iam:*`, `organizations:*`, `account:*`, `sso:*`, `identitystore:*` | No identity changes, and no reads either: the agent has no need to map who can do what. |
| `sts:AssumeRole` (and `…WithSAML`, `…WithWebIdentity`), `sts:GetFederationToken`, `sts:GetSessionToken`, `sts:GetServiceBearerToken` | No chaining. A same-account role whose trust policy names this role could otherwise be assumed with no identity policy at all. |
| `ecr:GetAuthorizationToken`, `ec2:GetPasswordData`, `redshift:GetClusterCredentials*` | Each hands back a credential (registry login, Windows admin password, database login). |
| `secretsmanager:GetSecretValue`, `secretsmanager:BatchGetSecretValue` | Secret values. `DescribeSecret`/`ListSecrets` (names only) still work. |
| `ssm:GetParameter`, `ssm:GetParameters`, `ssm:GetParametersByPath`, `ssm:GetParameterHistory` | SSM has no condition key for `WithDecryption`, so "deny only with decryption" can't be written; plain `String` parameters often hold config secrets too. `DescribeParameters` still lists names. |
| `kms:Decrypt` | Stops decryption on every path (SecureString parameters, SSE-KMS objects, anything encrypted with a customer key). |
| `s3:GetObject`, `s3:GetObjectVersion`, `s3:GetObjectTorrent`, unless the session has the tag `beagle-s3-objects=read` | Object contents are data, not metadata. Listing buckets and keys still works. The runner sets the tag only when the plan says `s3-objects`; a session without it is denied (a missing tag fails closed). The trust policy lets the assumer set that one tag key and no other. |

Other guards:

- The role's trust policy allows only `beagle-sandbox-assumer`, and only
  with a session name starting `sandbox-`, so CloudTrail names the run.
- `MaxSessionDuration` is 3600: no key outlives an hour. The runner asks
  for `min(1 h, wall clock left)` (STS's floor is 15 minutes) and mints new
  keys before any iteration that would start with under 15 minutes left.
- The assumer user can call `sts:AssumeRole` and `sts:TagSession` on this
  one role and nothing else. Its key is created by hand, not by the stack,
  so the secret never appears in stack outputs or events.
- The runner calls the AWS CLI with its environment cleared and
  `AWS_CONFIG_FILE`/`AWS_SHARED_CREDENTIALS_FILE` set to `/dev/null`: no
  profile, SSO session or other account on the Mac can be used by mistake.

**Residual risk (still readable):** `ReadOnlyAccess` returns some data
that can hold secrets: Lambda environment variables
(`lambda:GetFunctionConfiguration`, even `ListFunctions`), ECS task
definitions, CloudFormation template parameters, EC2 user data, DynamoDB
items, CloudWatch log events. Denying them piecemeal would leave gaps
anyway. Keep secrets out of those places in the personal account, or keep
the plan's `AWS:` line to the services it needs (the proxy only reaches
those endpoints).

## Removing it

```sh
aws iam list-access-keys --user-name beagle-sandbox-assumer --profile <your-personal-profile>
aws iam delete-access-key --user-name beagle-sandbox-assumer --access-key-id <key-id> --profile <your-personal-profile>
aws cloudformation delete-stack --stack-name beagle-sandbox-readonly --region us-east-1 --profile <your-personal-profile>
security delete-generic-password -s beagle-sandbox.aws-assumer-key.v2 -a beagle
```
