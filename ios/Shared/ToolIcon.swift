import UIKit

/// The face of a beagle tool that pushes to the phone: its name, its SF Symbol and its tint.
///
/// Compiled into the app (the home screen draws the symbol) and the notification service
/// extension (it draws the symbol white on a tinted tile as the push's sender picture), so the
/// two never disagree. `beagle` is the app itself, for a test push.
nonisolated struct ToolIcon: Equatable, Sendable {
  /// The `beagle.tool` a push carries, e.g. "scout".
  let id: String
  /// The name shown as the push's sender, e.g. "Scout".
  let name: String
  /// The SF Symbol for the tool, the same one the home screen shows.
  let systemImage: String
  /// The tile's colour, as sRGB red, green and blue in 0…1.
  let tint: [Double]

  static let scout = ToolIcon(
    id: "scout", name: "Scout", systemImage: "binoculars", tint: [0.20, 0.47, 0.96])
  static let rex = ToolIcon(
    id: "rex", name: "Rex", systemImage: "terminal", tint: [0.16, 0.66, 0.42])
  static let agent = ToolIcon(
    id: "agent", name: "Agent", systemImage: "cpu", tint: [0.55, 0.33, 0.89])
  static let beagle = ToolIcon(
    id: "beagle", name: "Beagle", systemImage: "pawprint.fill", tint: [0.86, 0.47, 0.18])
  static let rca = ToolIcon(
    id: "rca", name: "RCA", systemImage: "stethoscope", tint: [0.85, 0.22, 0.27])
  static let tandem = ToolIcon(
    id: "tandem", name: "Tandem", systemImage: "arrow.triangle.pull", tint: [0.07, 0.60, 0.68])
  static let recap = ToolIcon(
    id: "recap", name: "Recap", systemImage: "doc.text.magnifyingglass",
    tint: [0.80, 0.62, 0.10])
  static let standup = ToolIcon(
    id: "standup", name: "Standup", systemImage: "person.3", tint: [0.88, 0.30, 0.58])
  static let serverMode = ToolIcon(
    id: "server-mode", name: "Server mode", systemImage: "server.rack", tint: [0.40, 0.45, 0.53])
  static let sandbox = ToolIcon(
    id: "sandbox", name: "Sandbox", systemImage: "shippingbox", tint: [0.62, 0.42, 0.24])

  /// Every tool a push can name.
  static let all: [ToolIcon] = [
    scout, rex, agent, rca, tandem, recap, standup, serverMode, sandbox, beagle,
  ]

  /// The tool a push's `beagle.tool` names; nil for one the app doesn't know.
  static func named(_ id: String) -> ToolIcon? { all.first { $0.id == id } }

  /// The tile's colour.
  var color: UIColor {
    UIColor(
      red: tint.first ?? 0, green: tint.dropFirst().first ?? 0, blue: tint.last ?? 0, alpha: 1)
  }

  /// The symbol drawn white on a rounded tile of the tint, as PNG.
  ///
  /// - Parameter side: the tile's width and height in points.
  /// - Returns: the PNG, or nil if the symbol is missing.
  func png(side: CGFloat = 256) -> Data? {
    let config = UIImage.SymbolConfiguration(pointSize: side * 0.5, weight: .semibold)
    guard
      let symbol = UIImage(systemName: systemImage, withConfiguration: config)?
        .withTintColor(.white, renderingMode: .alwaysOriginal)
    else { return nil }
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    format.opaque = false
    let size = CGSize(width: side, height: side)
    let image = UIGraphicsImageRenderer(size: size, format: format).image { _ in
      let tile = CGRect(origin: .zero, size: size)
      color.setFill()
      UIBezierPath(roundedRect: tile, cornerRadius: side * 0.225).fill()
      let fit = min(side * 0.6 / symbol.size.width, side * 0.6 / symbol.size.height)
      let drawn = CGSize(width: symbol.size.width * fit, height: symbol.size.height * fit)
      symbol.draw(
        in: CGRect(
          x: (side - drawn.width) / 2, y: (side - drawn.height) / 2,
          width: drawn.width, height: drawn.height))
    }
    return image.pngData()
  }
}
