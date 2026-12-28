import BeagleAPI
import BeaglePairing
import Observation
import SwiftUI

/// What the home screen knows about the Mac's server mode, shared by ``ServerModeSection`` (the
/// card) and the extend sheet (`serverModeExtendSheet(_:)`).
///
/// The sheet hangs off the screen, not the card: a sheet attached inside a `List` never shows.
@Observable @MainActor public final class ServerModeStatus {
  /// The last answer from `GET /v1/server-mode` (or an extend), and the last error.
  public private(set) var remote = Remote<ServerMode>()
  /// The Mac didn't answer, which reads as off (beagle serve runs only in server mode).
  public private(set) var unreachable = false
  /// The extend sheet is showing; a `beagle://server-mode/extend` link sets it.
  public var extendShown = false

  /// Nothing loaded yet.
  public init() {}

  /// Opens the extend sheet (the card's Extend button).
  func showExtend() { extendShown = true }

  /// The Mac (its id) the status is about; a different one starts it over.
  private(set) var mac: String?

  /// Starts over for Mac `id`: nothing loaded, no sheet.
  func reset(for id: String?) {
    mac = id
    remote = Remote()
    unreachable = false
    extendShown = false
  }

  /// Reads `GET /v1/server-mode`; a Mac that refuses the connection or doesn't answer is off.
  func load(_ api: BeagleAPI) async {
    let result = await Remote.fetch { try await api.serverMode() }
    if case .failure(let error) = result, ServerModeSection.meansOff(error) {
      unreachable = true
      remote.apply(.success(ServerMode(on: false)))
    } else {
      if result != nil { unreachable = false }
      remote.apply(result)
    }
  }

  /// Shows an extend's answer, which is server mode as it is now.
  func extended(_ mode: ServerMode) {
    unreachable = false
    remote.apply(.success(mode))
  }
}

extension View {
  /// Presents server mode's extend sheet while `status.extendShown` is set.
  ///
  /// Attach it to the screen that holds ``ServerModeSection`` (outside its `List`).
  public func serverModeExtendSheet(_ status: ServerModeStatus) -> some View {
    modifier(ExtendSheetPresenter(status: status))
  }
}

private struct ExtendSheetPresenter: ViewModifier {
  @Bindable var status: ServerModeStatus
  @Environment(Pairing.self) private var pairing

  func body(content: Content) -> some View {
    content.sheet(isPresented: $status.extendShown) {
      ServerModeExtendSheet(
        mode: status.remote.value, api: pairing.api, onExtended: status.extended)
    }
  }
}
