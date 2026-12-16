import Foundation
import Security

/// What the app shares with this extension (lib/core/push/push_share.dart):
/// the push key's seed, the paired hubs and the words for each kind. A
/// keychain item in a group only Camstead's app and extension can read.
struct PushShare {
  let seed: Data
  let hubIds: [String]
  let labels: [String: String]
  /// Each kind's alert title as a sentence, `{camera}` where the camera's
  /// name goes ("{camera} saw someone"). Shares
  /// written before them have only [labels].
  var sentences: [String: String] = [:]
  /// Where each hub's alert pictures wait (its helper).
  var helpers: [String: String] = [:]
  /// App lock's "Hide pictures on the lock screen": iOS can't hide one
  /// there only, so the extension adds none. Unset means on.
  var hidePictures = true
  /// The ring's sound this phone picked (ADR 0119): a CAF the app made in
  /// its `Library/Sounds`, where iOS finds it by name. Nil: iOS's default.
  var ringSound: String? = nil
  /// Hubs whose alerts can't be snoozed (the hub is inside this phone).
  var noSnooze: [String] = []

  static let service = "camstead.push"
  static let account = "share"

  static func read(group: String) -> PushShare? {
    let query: [CFString: Any] = [
      kSecClass: kSecClassGenericPassword,
      kSecAttrService: service,
      kSecAttrAccount: account,
      kSecAttrAccessGroup: group,
      kSecReturnData: true,
      kSecMatchLimit: kSecMatchLimitOne,
    ]
    var item: CFTypeRef?
    guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess,
      let data = item as? Data
    else { return nil }
    return parse(data)
  }

  static func parse(_ data: Data) -> PushShare? {
    guard let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
      json["v"] as? Int == 1,
      let seed = (json["seed"] as? String).flatMap(PushAlert.base64url), seed.count == 32,
      let hubIds = json["hubIds"] as? [String]
    else { return nil }
    return PushShare(
      seed: seed, hubIds: hubIds, labels: json["labels"] as? [String: String] ?? [:],
      sentences: json["sentences"] as? [String: String] ?? [:],
      helpers: json["helpers"] as? [String: String] ?? [:],
      hidePictures: json["hidePictures"] as? Bool ?? true,
      ringSound: (json["ringSound"] as? String).flatMap { isRingSoundName($0) ? $0 : nil },
      noSnooze: json["noSnooze"] as? [String] ?? [])
  }

  /// The buttons under an ordinary alert: the category the app registered.
  func category(for alert: PushAlert) -> String {
    noSnooze.contains(alert.hubId) ? PushAlert.settingsCategory : PushAlert.category
  }

  /// Only the app's own names (`camstead-ring-<8 hex>.caf`, RingSound.swift
  /// in the app): never a path.
  static func isRingSoundName(_ name: String) -> Bool {
    let prefix = "camstead-ring-"
    guard name.hasPrefix(prefix), name.hasSuffix(".caf") else { return false }
    let hex = name.dropFirst(prefix.count).dropLast(4)
    return hex.count == 8 && hex.allSatisfy { "0123456789abcdef".contains($0) }
  }

  /// The alert's title: a sentence with the camera as its subject, as the
  /// app says it ("Front Door saw someone"; a ring: "Someone rang Front
  /// Door"); from an older share, the word for its kind ("Person").
  func title(for alert: PushAlert) -> String? {
    let key = alert.ring != nil ? "ring" : alert.kind
    if let sentence = sentences[key] ?? sentences["motion"] {
      return sentence.replacingOccurrences(of: "{camera}", with: alert.cameraName)
    }
    if alert.ring != nil, let ring = labels["ring"] { return ring }
    return labels[alert.kind] ?? labels["motion"]
  }

  /// The alert's text: what happened in words when the event has a caption,
  /// else nothing when the title is a sentence (it names the camera); from an
  /// older share, the camera. With [hidePictures] no caption either: it
  /// tells what the camera saw, and iOS shows the text on the lock screen
  /// (Android keeps the whole alert private then, push_delivery.dart).
  func body(for alert: PushAlert) -> String {
    if sentences.isEmpty { return alert.cameraName }
    return hidePictures ? "" : alert.caption ?? ""
  }
}
