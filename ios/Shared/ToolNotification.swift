import Intents
import UserNotifications

/// Turns a push into a communication notification "from" its tool (docs/serve-push.md).
///
/// iOS then draws the tool's icon as the big picture on the left, with a small Beagle badge.
/// Anything it can't do (no `beagle.tool`, a tool it doesn't know, a symbol that won't draw,
/// Intents refusing the update) leaves the push as it came.
nonisolated enum ToolNotification {
  /// The tool a push names in its `beagle.tool`; nil when there is none or the app doesn't know it.
  static func tool(in userInfo: [AnyHashable: Any]) -> ToolIcon? {
    guard let beagle = userInfo["beagle"] as? [String: Any], let id = beagle["tool"] as? String
    else { return nil }
    return ToolIcon.named(id)
  }

  /// The Mac a push names in its `beagle.machine` (`beagle serve` on several Macs,
  /// docs/multi-mac.md): its id and label; nil from an older Mac.
  static func machine(in userInfo: [AnyHashable: Any]) -> (id: String, label: String)? {
    guard let beagle = userInfo["beagle"] as? [String: Any],
      let machine = beagle["machine"] as? [String: Any], let id = machine["id"] as? String,
      !id.isEmpty
    else { return nil }
    let label = (machine["label"] as? String)?.trimmingCharacters(in: .whitespaces) ?? ""
    return (id, label)
  }

  /// The banner's bold line with the sending Mac's label first: "Studio · rate-limit-the-api".
  ///
  /// - Parameters:
  ///   - group: the conversation's name (``groupName(title:tool:)``), if any.
  ///   - label: the Mac's label; empty or nil leaves `group` as it is.
  /// - Returns: the labelled name, or nil when there is neither.
  static func labelled(_ group: String?, by label: String?) -> String? {
    guard let label, !label.isEmpty else { return group }
    return group.map { "\(label) · \($0)" } ?? label
  }

  /// The conversation's name, the banner's bold line: the push's title without a leading
  /// "<tool name> · " ("Scout · rate-limit-the-api" → "rate-limit-the-api").
  ///
  /// - Parameters:
  ///   - title: the push's title.
  ///   - tool: the tool the push is from.
  /// - Returns: the name, or nil when nothing is left of the title.
  static func groupName(title: String, tool: ToolIcon) -> String? {
    let prefix = "\(tool.name) · "
    let name = title.hasPrefix(prefix) ? String(title.dropFirst(prefix.count)) : title
    let trimmed = name.trimmingCharacters(in: .whitespaces)
    return trimmed.isEmpty ? nil : trimmed
  }

  /// The message text: iOS drops a group message's subtitle, so it leads the body.
  ///
  /// - Parameters:
  ///   - subtitle: the push's subtitle, e.g. "Blocked".
  ///   - body: the push's body.
  /// - Returns: "<subtitle>\n<body>", or whichever of them isn't empty.
  static func text(subtitle: String, body: String) -> String {
    [subtitle, body].filter { !$0.isEmpty }.joined(separator: "\n")
  }

  /// The message intent whose sender is `tool`, with its icon as the sender's picture.
  ///
  /// - Parameters:
  ///   - tool: the tool the push is from.
  ///   - conversation: groups the tool's pushes into one conversation (the push's `thread-id`,
  ///     or the tool's id when it has none).
  ///   - group: the conversation's name (``groupName(title:tool:)``); nil makes it a direct
  ///     message, titled with the tool's name.
  /// - Returns: the intent, or nil if the icon won't draw.
  static func intent(from tool: ToolIcon, conversation: String, group: String? = nil)
    -> INSendMessageIntent?
  {
    guard let png = tool.png() else { return nil }
    let sender = INPerson(
      personHandle: INPersonHandle(value: "beagle-\(tool.id)", type: .unknown),
      nameComponents: nil, displayName: tool.name, image: INImage(imageData: png),
      contactIdentifier: nil, customIdentifier: "beagle-\(tool.id)")
    // iOS shows a group (named, with the message's sender) only with two or more recipients:
    // the phone's owner and the tool.
    let me = INPerson(
      personHandle: INPersonHandle(value: "beagle-me", type: .unknown), nameComponents: nil,
      displayName: nil, image: nil, contactIdentifier: nil, customIdentifier: "beagle-me",
      isMe: true, suggestionType: .none)
    let intent = INSendMessageIntent(
      recipients: group == nil ? nil : [me, sender], outgoingMessageType: .outgoingMessageText,
      content: nil,
      speakableGroupName: group.map { INSpeakableString(spokenPhrase: $0) },
      conversationIdentifier: conversation, serviceName: nil,
      sender: sender, attachments: nil)
    intent.setImage(INImage(imageData: png), forParameterNamed: \.sender)
    // A group's picture is the group image, not the sender's: keep it the tool's icon.
    if group != nil {
      intent.setImage(INImage(imageData: png), forParameterNamed: \.speakableGroupName)
    }
    return intent
  }

  /// `content` as a communication notification from its tool, or `content` unchanged.
  ///
  /// A group conversation named after the push's title (the project or session), from the
  /// tool. Donates the interaction (incoming) so iOS shows it as a message from the tool.
  static func updating(_ content: UNNotificationContent) -> UNNotificationContent {
    guard let tool = tool(in: content.userInfo) else { return content }
    let machine = machine(in: content.userInfo)
    // The same project on two Macs is two conversations.
    let thread = content.threadIdentifier.isEmpty ? tool.id : content.threadIdentifier
    let conversation = machine.map { "\(thread)@\($0.id)" } ?? thread
    let group = labelled(groupName(title: content.title, tool: tool), by: machine?.label)
    guard let intent = intent(from: tool, conversation: conversation, group: group) else {
      return content
    }
    let interaction = INInteraction(intent: intent, response: nil)
    interaction.direction = .incoming
    interaction.donate(completion: nil)
    var message = content
    if group != nil, !content.subtitle.isEmpty,
      let copy = content.mutableCopy() as? UNMutableNotificationContent
    {
      copy.body = text(subtitle: content.subtitle, body: content.body)
      copy.subtitle = ""
      message = copy
    }
    return (try? message.updating(from: intent)) ?? content
  }
}
