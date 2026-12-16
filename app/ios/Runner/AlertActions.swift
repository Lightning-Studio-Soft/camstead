import Flutter
import UIKit
import UserNotifications

/// `camstead/alert_actions` (lib/core/push/alert_actions.dart): "Snooze 1
/// hour" under a camera's alert, without opening the app, and iOS Settings'
/// way in to the app's alerts. The running app answers; with the app closed,
/// Dart runs in an engine without a screen. A push's `v` and `ciphertext` go
/// to Dart, which has the key to read them.
final class AlertActions: NSObject, FlutterPlugin {
  /// `EventAlerts.snooze`.
  static let snooze = "event.snooze"

  /// `EventAlerts.settings`: "Alert settings", which opens the app.
  static let settings = "event.settings"

  /// A ring's Dismiss (lib/core/push/ring_sound.dart): opens nothing.
  private static let dismiss = "ring.dismiss"

  /// Under a notification that says what a snooze did: the alert it was for.
  private static let alertKey = "camsteadAlert"

  /// The app's own engine, while there is one.
  private static weak var app: AlertActions?
  /// Settings asked for before Dart listened.
  private static var waiting: [String: Any]?
  /// The alert that started the app, until Dart asks (lib/core/push/alert_launch.dart).
  private static var launch: [String: Any]?
  /// Dart has asked for the last time: from now on Firebase's taps reach it.
  private static var started = false
  private static var headless: HeadlessSnooze?

  private let channel: FlutterMethodChannel
  private var listening = false

  private init(channel: FlutterMethodChannel) {
    self.channel = channel
  }

  static func register(with registrar: FlutterPluginRegistrar) {
    let channel = FlutterMethodChannel(
      name: "camstead/alert_actions", binaryMessenger: registrar.messenger())
    let plugin = AlertActions(channel: channel)
    registrar.addMethodCallDelegate(plugin, channel: channel)
    app = plugin
  }

  func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    switch call.method {
    case "launch":
      result(Self.launch)
      Self.launch = nil
      if call.arguments as? Bool == true { Self.started = true }
    case "takeSettings":
      listening = true
      result(Self.waiting)
      // The same tap: not opened again when Dart asks for the last time.
      if Self.waiting != nil { Self.launch = nil }
      Self.waiting = nil
    default:
      result(FlutterMethodNotImplemented)
    }
  }

  /// The tap or button that started the app: Dart asks for it before it draws. A tap comes
  /// with the scene (`SceneDelegate`); a button (a ring's Answer) doesn't (iOS 27), so the app
  /// delegate passes it on too. It may come after Dart first asked, and Firebase loses what it
  /// reports before Dart listens: kept here until Dart asks for the last time, as it listens.
  static func launched(by response: UNNotificationResponse) {
    guard !started, response.actionIdentifier != dismiss else { return }
    let info = response.notification.request.content.userInfo
    let tapped = response.actionIdentifier == UNNotificationDefaultActionIdentifier
    // What a snooze said: its camera's alerts (`opened`).
    let said = info[alertKey] as? [String: Any]
    if said != nil && !tapped { return }
    // `openSettings` reaches Dart by itself once it listens.
    if app?.listening == true && (said != nil || response.actionIdentifier == settings) { return }
    var push = said.map { data($0) } ?? data(info)
    guard push["ciphertext"] != nil else { return }
    if said != nil {
      push["action"] = settings
    } else if !tapped {
      push["action"] = response.actionIdentifier
    }
    launch = push
  }

  /// iOS Settings' "Camstead Notification Settings", from an alert or not.
  static func openSettings(_ info: [AnyHashable: Any]) {
    let push = data(info)
    if let app, app.listening {
      app.channel.invokeMethod("settings", arguments: push)
    } else {
      waiting = push
    }
  }

  /// What a snooze said was tapped: its camera's alerts. False: not ours.
  static func opened(_ response: UNNotificationResponse) -> Bool {
    let info = response.notification.request.content.userInfo
    guard let alert = info[alertKey] as? [String: Any] else { return false }
    if response.actionIdentifier == UNNotificationDefaultActionIdentifier { openSettings(alert) }
    return true
  }

  static func isOurs(_ notification: UNNotification) -> Bool {
    notification.request.content.userInfo[alertKey] != nil
  }

  /// Snoozes the alert's camera, says what happened, then calls [done]: iOS
  /// gives about 30 seconds.
  static func snooze(_ notification: UNNotification, done: @escaping () -> Void) {
    let content = notification.request.content
    let push = data(content.userInfo)
    var finished = false
    let finish: (Any?) -> Void = { answer in
      DispatchQueue.main.async {
        guard !finished else { return }
        finished = true
        headless = nil
        show(answer as? [String: Any] ?? [:], for: push, thread: content.threadIdentifier, then: done)
      }
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 25) { finish(nil) }
    if let app, app.listening {
      app.channel.invokeMethod("snooze", arguments: push, result: finish)
    } else {
      headless = HeadlessSnooze(push: push, finish: finish)
    }
  }

  /// Quietly in the list once it's done; a banner when it isn't.
  private static func show(
    _ answer: [String: Any], for push: [String: Any], thread: String, then done: @escaping () -> Void
  ) {
    let ok = answer["ok"] as? Bool ?? false
    let content = UNMutableNotificationContent()
    content.title = answer["title"] as? String ?? "Couldn't snooze"
    content.body = answer["body"] as? String ?? "Tap to try in Camstead"
    content.interruptionLevel = ok ? .passive : .active
    content.threadIdentifier = thread
    content.userInfo = [alertKey: push]
    // One per camera: a later answer replaces it.
    let request = UNNotificationRequest(
      identifier: "snooze:\(thread)", content: content, trigger: nil)
    UNUserNotificationCenter.current().add(request) { _ in DispatchQueue.main.async(execute: done) }
  }

  private static func data(_ info: [AnyHashable: Any]) -> [String: Any] {
    var push: [String: Any] = [:]
    for key in ["v", "ciphertext"] { push[key] = info[key] as? String }
    return push
  }
}

/// `alertActionsHeadless` in an engine of its own, while the app is closed.
private final class HeadlessSnooze {
  private let engine = FlutterEngine(
    name: "camstead.alert_actions", project: nil, allowHeadlessExecution: true)
  private let channel: FlutterMethodChannel

  init(push: [String: Any], finish: @escaping (Any?) -> Void) {
    engine.run(
      withEntrypoint: "alertActionsHeadless",
      libraryURI: "package:camstead/core/push/alert_actions.dart")
    channel = FlutterMethodChannel(
      name: "camstead/alert_actions", binaryMessenger: engine.binaryMessenger)
    channel.setMethodCallHandler { call, result in
      switch call.method {
      case "pending": result(push)
      case "done":
        result(nil)
        finish(call.arguments)
      default: result(FlutterMethodNotImplemented)
      }
    }
    GeneratedPluginRegistrant.register(with: engine)
  }

  deinit { engine.destroyContext() }
}
