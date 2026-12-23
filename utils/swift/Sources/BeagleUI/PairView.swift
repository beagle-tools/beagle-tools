import BeaglePairing
import SwiftUI

/// Pairs the app with `beagle serve`: scan the QR code `beagle serve pair`
/// prints, or paste its link, or type the server and token.
public struct PairView: View {
  @Environment(Pairing.self) private var pairing
  @Environment(\.dismiss) private var dismiss

  /// A link that opened the app (`beagle://pair?…`), shown for confirmation.
  var initialLink: String
  /// This device can scan QR codes (``QRScanner/isAvailable``; never in the simulator).
  let canScan: Bool

  @State private var form = PairForm()

  /// The pair screen, pre-filled with `initialLink` when a link opened the app.
  public init(initialLink: String = "") {
    self.init(initialLink: initialLink, canScan: QRScanner.isAvailable)
  }

  /// The pair screen, saying whether the device can scan (tests draw both).
  init(initialLink: String, canScan: Bool) {
    self.initialLink = initialLink
    self.canScan = canScan
  }

  /// The view's content.
  public var body: some View {
    @Bindable var form = form
    return NavigationStack {
      Form {
        Section {
          if canScan {
            Button("Scan the QR code", systemImage: "qrcode.viewfinder") { form.scanning = true }
              .accessibilityIdentifier("pair.scan")
          } else {
            Label("Scanning needs the camera. Paste the link instead.", systemImage: "camera")
              .foregroundStyle(.secondary)
          }
        } footer: {
          Text("On your Mac, run `beagle serve pair` and scan the code it shows.")
        }

        Section("Or paste the link") {
          TextField("beagle://pair?url=…&token=…", text: $form.link, axis: .vertical)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .accessibilityIdentifier("pair.link")
        }

        Section("Or type the server and token") {
          TextField("https://mac.example.ts.net:<port>", text: $form.server)
            .keyboardType(.URL)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .accessibilityIdentifier("pair.server")
          // Not a password: keep iOS from offering to save it to Passwords
          // (the app keeps it in its own Keychain item).
          SecureField("Token", text: $form.token)
            .textContentType(.oneTimeCode)
            .accessibilityIdentifier("pair.token")
        }

        if let problem = form.problem {
          Section {
            Label(problem, systemImage: "exclamationmark.triangle")
              .foregroundStyle(.red)
              .accessibilityIdentifier("pair.problem")
          }
        }
      }
      .navigationTitle("Pair with your Mac")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }.accessibilityIdentifier("pair.cancel")
        }
        ToolbarItem(placement: .confirmationAction) {
          if form.working {
            ProgressView()
          } else {
            Button("Pair") { Task { await pair() } }
              .disabled(!form.canSubmit)
              .accessibilityIdentifier("pair.submit")
          }
        }
      }
      // The camera: only on a device (never in tests); the app's UI tests can't scan either.
      .fullScreenCover(isPresented: $form.scanning) {
        ScannerSheet { scanned in Task { await pair(scanned: scanned) } }
      }
      .onAppear { form.start(with: initialLink) }
    }
  }

  private func pair(scanned: String? = nil) async {
    if await form.pair(with: pairing, scanned: scanned) { dismiss() }
  }
}

/// What the pair screen holds and does, apart from drawing it.
@Observable @MainActor final class PairForm {
  /// The pasted (or scanned) link.
  var link = ""
  /// The typed server address.
  var server = ""
  /// The typed token.
  var token = ""
  /// The camera is showing.
  var scanning = false
  /// A pairing is being checked.
  private(set) var working = false
  /// Why the last try failed.
  private(set) var problem: String?

  /// There is a link, or a server and a token, to pair with.
  var canSubmit: Bool { !link.isEmpty || (!server.isEmpty && !token.isEmpty) }

  /// Fills in the link that opened the app, unless one is already there.
  func start(with initialLink: String) {
    if link.isEmpty { link = initialLink }
  }

  /// Pairs with the link (`scanned`, else the one entered), or else the server and token typed;
  /// true when paired, else ``problem`` says why.
  func pair(with pairing: Pairing, scanned: String? = nil) async -> Bool {
    if let scanned {
      scanning = false
      link = scanned
    }
    problem = nil
    working = true
    defer { working = false }
    do {
      let parsed =
        link.isEmpty
        ? try PairingLink(server: server, token: token) : try PairingLink.parse(link)
      try await pairing.pair(parsed)
      return true
    } catch {
      problem = error.localizedDescription
      return false
    }
  }
}

/// The camera with a close button over it.
struct ScannerSheet: View {
  let onScan: (String) -> Void
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    QRScanner(onScan: onScan)
      .ignoresSafeArea()
      .overlay(alignment: .topTrailing) {
        Button("Close", systemImage: "xmark.circle.fill") { dismiss() }
          .accessibilityIdentifier("scanner.close")
          .labelStyle(.iconOnly)
          .font(.largeTitle)
          .padding()
      }
  }
}
