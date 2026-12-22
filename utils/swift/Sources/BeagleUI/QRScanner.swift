import SwiftUI
import VisionKit

/// A full-screen camera that reports the first QR code it reads.
///
/// Uses VisionKit's DataScannerViewController (needs a camera; not in the simulator).
public struct QRScanner: UIViewControllerRepresentable {
  let onScan: (String) -> Void

  /// Calls `onScan` once, with the first QR code's text.
  public init(onScan: @escaping (String) -> Void) { self.onScan = onScan }

  // coverage: excluded (real OS adapter). The simulator has no camera, so the second half never
  // runs in tests.
  /// True when this device can scan (a camera, and camera access not refused).
  public static var isAvailable: Bool {
    DataScannerViewController.isSupported && DataScannerViewController.isAvailable
  }

  /// Makes the VisionKit scanner, looking for QR codes only.
  public func makeUIViewController(context: Context) -> DataScannerViewController {
    let scanner = DataScannerViewController(
      recognizedDataTypes: [.barcode(symbologies: [.qr])],
      qualityLevel: .balanced,
      isHighlightingEnabled: true)
    scanner.delegate = context.coordinator
    return scanner
  }

  /// Starts scanning once the scanner is on screen.
  public func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
    if !scanner.isScanning {
      try? scanner.startScanning()
    }
  }

  /// Stops scanning when the scanner goes away.
  public static func dismantleUIViewController(
    _ scanner: DataScannerViewController, coordinator: Coordinator
  ) {
    scanner.stopScanning()
  }

  /// The delegate that receives the scanner's results.
  public func makeCoordinator() -> Coordinator { Coordinator(onScan: onScan) }

  /// Receives the scanner's results.
  public final class Coordinator: NSObject, DataScannerViewControllerDelegate {
    let onScan: (String) -> Void
    private var done = false

    init(onScan: @escaping (String) -> Void) { self.onScan = onScan }

    // coverage: excluded (real OS adapter). The camera's results: a `RecognizedItem` can't be
    // made outside VisionKit. The logic is `report(_:)`, tested.
    /// Reports the first QR code's text, once.
    public func dataScanner(
      _ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem],
      allItems: [RecognizedItem]
    ) {
      let texts = addedItems.map { item -> String? in
        guard case .barcode(let code) = item else { return nil }
        return code.payloadStringValue
      }
      if report(texts) { dataScanner.stopScanning() }
    }

    /// Calls `onScan` with the first text in `texts` (nil for an item that isn't a readable QR
    /// code), unless it already did; true when it did now.
    func report(_ texts: [String?]) -> Bool {
      guard !done, let text = texts.lazy.compactMap({ $0 }).first else { return false }
      done = true
      onScan(text)
      return true
    }
  }
}
