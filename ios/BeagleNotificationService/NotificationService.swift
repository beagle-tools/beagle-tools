import UserNotifications

/// Runs for every push marked `mutable-content` before iOS shows it: makes it a communication
/// notification from its tool (``ToolNotification``), so the tool's icon is the big picture.
///
/// Out of time or out of luck, the push is shown as it came.
nonisolated final class NotificationService: UNNotificationServiceExtension {
  private var contentHandler: ((UNNotificationContent) -> Void)?
  private var original: UNNotificationContent?

  override func didReceive(
    _ request: UNNotificationRequest,
    withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
  ) {
    self.contentHandler = contentHandler
    original = request.content
    let updated = ToolNotification.updating(request.content)
    deliver(updated)
  }

  override func serviceExtensionTimeWillExpire() {
    if let original { deliver(original) }
  }

  /// Hands `content` to iOS once; later calls do nothing.
  private func deliver(_ content: UNNotificationContent) {
    guard let handler = contentHandler else { return }
    contentHandler = nil
    handler(content)
  }
}
