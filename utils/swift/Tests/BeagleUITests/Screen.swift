import SwiftUI
import Testing
import UIKit

/// A SwiftUI view on screen in a test: laid out in a window, read and tapped through the
/// accessibility tree (by `accessibilityIdentifier` or label), the way the app's UI tests and
/// VoiceOver see it.
///
/// SwiftUI builds its accessibility tree only when an assistive technology is running, so the
/// first screen turns on the same automation switch XCTest's UI testing turns on
/// (`_AXSSetAutomationEnabled` in libAccessibility, as KIF does). Nothing else is faked: a tap is
/// `accessibilityActivate()`, which runs the button's own action.
@MainActor
final class Screen {
  let window: UIWindow
  let host: UIViewController

  /// Shows `view`, as the app's root, with server mode's refresh loops seeing an active scene.
  init(_ view: some View) {
    Self.enableAccessibility()
    UIView.setAnimationsEnabled(false)
    host = UIHostingController(rootView: view.environment(\.scenePhase, .active))
    window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 1400))
    window.rootViewController = host
    window.makeKeyAndVisible()
    host.view.layoutIfNeeded()
  }

  /// Takes the view off screen (its `.task`s are cancelled, `onDisappear` runs).
  func close() async {
    host.presentedViewController?.dismiss(animated: false)
    window.rootViewController = nil
    window.isHidden = true
    await settle()
  }

  /// Lets SwiftUI update and `.task`s and stub answers run.
  func settle(_ rounds: Int = 20) async {
    for _ in 0..<rounds {
      await Task.yield()
      window.layoutIfNeeded()
      host.presentedViewController?.view.layoutIfNeeded()
    }
  }

  /// Settles until `condition` holds (at most a few thousand rounds, no clock).
  func settle(until condition: () -> Bool, sourceLocation: SourceLocation = #_sourceLocation)
    async
  {
    for _ in 0..<3000 where !condition() {
      await settle(1)
    }
    if !condition() {
      Issue.record("the screen never got there", sourceLocation: sourceLocation)
    }
  }

  /// Every accessibility element on screen, presented sheets and dialogs included.
  var elements: [NSObject] {
    var found: [NSObject] = []
    var roots: [NSObject] = [window]
    var presented = host.presentedViewController
    while let controller = presented {
      roots.append(controller.view)
      presented = controller.presentedViewController
    }
    for root in roots { Self.walk(root, depth: 0) { found.append($0) } }
    return found
  }

  /// The element whose identifier or label is `name`, if it is on screen.
  func element(_ name: String) -> NSObject? {
    elements.first { Self.identifier($0) == name || $0.accessibilityLabel == name }
  }

  /// Whether something with identifier or label `name` is on screen.
  func shows(_ name: String) -> Bool { element(name) != nil }

  /// The label of the element with identifier `id` (its text, for a `Text`).
  func label(_ id: String) -> String? { element(id)?.accessibilityLabel }

  /// Every label on screen, joined, to look for a sentence in.
  var text: String { elements.compactMap(\.accessibilityLabel).joined(separator: "\n") }

  /// The pull-to-refresh control `.refreshable` put on screen, if any.
  var refreshControl: UIRefreshControl? {
    func find(_ view: UIView) -> UIRefreshControl? {
      if let control = view as? UIRefreshControl { return control }
      return view.subviews.lazy.compactMap(find).first
    }
    return find(window)
  }

  /// Taps what `name` identifies or labels, then settles.
  func tap(_ name: String, sourceLocation: SourceLocation = #_sourceLocation) async {
    guard let element = element(name) else {
      Issue.record("nothing called \(name) on screen:\n\(text)", sourceLocation: sourceLocation)
      return
    }
    _ = element.accessibilityActivate()
    await settle()
  }

  /// SwiftUI's accessibility nodes answer `accessibilityIdentifier` without declaring
  /// `UIAccessibilityIdentification`, so ask by selector.
  private static func identifier(_ object: NSObject) -> String? {
    let getter = NSSelectorFromString("accessibilityIdentifier")
    guard object.responds(to: getter) else { return nil }
    return object.perform(getter)?.takeUnretainedValue() as? String
  }

  private static func walk(_ object: NSObject, depth: Int, _ visit: (NSObject) -> Void) {
    guard depth < 60 else { return }
    visit(object)
    if let children = object.accessibilityElements {
      for case let child as NSObject in children { walk(child, depth: depth + 1, visit) }
    } else if case let count = object.accessibilityElementCount(), count != NSNotFound {
      for index in 0..<max(0, count) {
        if let child = object.accessibilityElement(at: index) as? NSObject {
          walk(child, depth: depth + 1, visit)
        }
      }
    }
    if let view = object as? UIView {
      for sub in view.subviews { walk(sub, depth: depth + 1, visit) }
    }
  }

  private static var accessibilityOn = false

  private static func enableAccessibility() {
    guard !accessibilityOn,
      let library = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW),
      let symbol = dlsym(library, "_AXSSetAutomationEnabled")
    else { return }
    typealias SetEnabled = @convention(c) (Int32) -> Void
    unsafeBitCast(symbol, to: SetEnabled.self)(1)
    accessibilityOn = true
  }
}
