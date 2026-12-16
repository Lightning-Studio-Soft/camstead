import CryptoKit
import Foundation

/// A Camstead alert, decrypted from a push v1 `ciphertext`
/// (contracts/push.md). The Dart twin is lib/core/push/push_cipher.dart;
/// both are checked against contracts/fixtures/push/event.json.
struct PushAlert: Equatable {
  let hubId: String
  let cameraId: String
  let kind: String
  let cameraName: String
  /// Where its picture waits, when the hub left one (contracts/push.md →
  /// Pictures).
  var picture: PushPicture? = nil
  /// A doorbell ring, not an ordinary alert (contracts/push.md → Doorbell
  /// rings, ADR 0023).
  var ring: PushRing? = nil
  /// What happened, in words: Cloud AI's description (`caption`), else the
  /// hub's own (`event.ai.caption`); contracts/push.md, ADR 0116.
  var caption: String? = nil

  /// The categories the app registers for an alert's buttons, "Snooze 1
  /// hour" and "Alert settings", and the second alone (`EventAlerts` in
  /// lib/core/push/alert_actions.dart).
  static let category = "camstead.event"
  static let settingsCategory = "camstead.event.settings"

  /// Tries each paired hub. Bad, oversized, wrong-hub, undecryptable and
  /// stale (more than 15 minutes from [now]) messages give nil.
  static func open(ciphertext: String, seed: Data, hubIds: [String], now: Date) -> PushAlert? {
    guard ciphertext.count <= 8192, let bytes = base64url(ciphertext), bytes.count >= 60,
      let device = try? Curve25519.KeyAgreement.PrivateKey(rawRepresentation: seed),
      let ephemeral = try? Curve25519.KeyAgreement.PublicKey(
        rawRepresentation: bytes.subdata(in: 0..<32)),
      let shared = try? device.sharedSecretFromKeyAgreement(with: ephemeral),
      let nonce = try? ChaChaPoly.Nonce(data: bytes.subdata(in: 32..<44)),
      let box = try? ChaChaPoly.SealedBox(
        nonce: nonce, ciphertext: bytes.subdata(in: 44..<(bytes.count - 16)),
        tag: bytes.subdata(in: (bytes.count - 16)..<bytes.count))
    else { return nil }
    for hubId in hubIds {
      let key = shared.hkdfDerivedSymmetricKey(
        using: SHA256.self, salt: Data("camstead-push-v1".utf8), sharedInfo: Data(hubId.utf8),
        outputByteCount: 32)
      guard let plain = try? ChaChaPoly.open(box, using: key) else { continue }
      return parse(plain, hubId: hubId, now: now)
    }
    return nil
  }

  static func parse(_ plain: Data, hubId: String, now: Date) -> PushAlert? {
    guard let json = try? JSONSerialization.jsonObject(with: plain) as? [String: Any],
      json["v"] as? Int == 1, json["hubId"] as? String == hubId,
      json["kind"] as? String == "event",
      let event = json["event"] as? [String: Any],
      let cameraId = event["cameraId"] as? String,
      let kind = event["kind"] as? String,
      let startedAt = (event["startedAt"] as? String).flatMap(date),
      abs(now.timeIntervalSince(startedAt)) <= 15 * 60,
      let cameraName = json["cameraName"] as? String, cameraName.count <= 200
    else { return nil }
    return PushAlert(
      hubId: hubId, cameraId: cameraId, kind: kind, cameraName: cameraName,
      picture: PushPicture(json: json["picture"]), ring: PushRing(json: json["ring"]),
      caption: text(json["caption"]) ?? text((event["ai"] as? [String: Any])?["caption"]))
  }

  /// A caption worth showing: a non-blank string of at most 500 characters,
  /// trimmed (the Dart twin's rule).
  static func text(_ value: Any?) -> String? {
    guard let s = value as? String, s.count <= 500 else { return nil }
    let trimmed = s.trimmingCharacters(in: .whitespacesAndNewlines)
    return trimmed.isEmpty ? nil : trimmed
  }

  /// RFC 3339 in UTC; fractions of a second (any number of digits) are
  /// dropped, the 15-minute window doesn't need them.
  static func date(_ s: String) -> Date? {
    let whole = s.replacingOccurrences(
      of: #"\.[0-9]+"#, with: "", options: .regularExpression)
    return ISO8601DateFormatter().date(from: whole)
  }

  static func base64url(_ s: String) -> Data? {
    var b = s.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
    b += String(repeating: "=", count: (4 - b.count % 4) % 4)
    return Data(base64Encoded: b)
  }
}

/// How a doorbell ring reaches this phone (`"ring": {"quiet": …}` in the
/// push). The Dart twin is `PushRing` in lib/core/push/push_cipher.dart;
/// both read contracts/fixtures/push/ring.json.
struct PushRing: Equatable {
  /// In the phone's quiet hours: listed, with no sound.
  let quiet: Bool

  init(quiet: Bool) {
    self.quiet = quiet
  }

  /// Nil unless the push is a ring.
  init?(json: Any?) {
    guard let j = json as? [String: Any] else { return nil }
    quiet = j["quiet"] as? Bool ?? false
  }

  /// The category the app registers with Answer and Dismiss
  /// (`RingAlerts.category` in lib/core/push/push_delivery.dart).
  static let category = "camstead.ring"
}

/// An alert's picture (contracts/push.md → Pictures, ADR 0019): sealed and
/// left with the hub's helper; its id and key came inside the push. The Dart
/// twin is lib/core/push/push_picture.dart; both open
/// contracts/fixtures/push/picture.json.
struct PushPicture: Equatable {
  let id: String
  let key: Data

  /// Nil unless a well-formed id (16 bytes, URL-safe base64) and key (32 bytes).
  init?(json: Any?) {
    guard let j = json as? [String: Any], let id = j["id"] as? String,
      id.count == 22,
      id.unicodeScalars.allSatisfy({
        CharacterSet.alphanumerics.contains($0) || $0 == "_" || $0 == "-"
      }),
      PushAlert.base64url(id)?.count == 16,
      let key = (j["key"] as? String).flatMap(PushAlert.base64url), key.count == 32
    else { return nil }
    self.id = id
    self.key = key
  }

  /// `nonce(12) || ChaCha20-Poly1305(jpeg) || tag(16)`, bound to the id.
  func open(_ sealed: Data) -> Data? {
    let s = Data(sealed)
    guard s.count >= 12 + 16, let nonce = try? ChaChaPoly.Nonce(data: s.subdata(in: 0..<12)),
      let box = try? ChaChaPoly.SealedBox(
        nonce: nonce, ciphertext: s.subdata(in: 12..<(s.count - 16)),
        tag: s.subdata(in: (s.count - 16)..<s.count))
    else { return nil }
    return try? ChaChaPoly.open(
      box, using: SymmetricKey(data: key), authenticating: Data("camstead-picture-v1:\(id)".utf8))
  }

  /// Where it waits at `helper` (the hub's helper as the app learned it,
  /// never an address from the push).
  func url(at helper: String) -> URL? {
    guard let base = URL(string: helper), base.scheme == "https" || base.scheme == "http" else {
      return nil
    }
    var trimmed = helper
    while trimmed.hasSuffix("/") { trimmed.removeLast() }
    return URL(string: "\(trimmed)/v1/relay/pictures/\(id)")
  }

  /// The picture from a helper's answer (`{"picture": "<base64url>"}`).
  func open(answer: Data) -> Data? {
    guard let json = try? JSONSerialization.jsonObject(with: answer) as? [String: Any],
      let sealed = (json["picture"] as? String).flatMap(PushAlert.base64url)
    else { return nil }
    return open(sealed)
  }

  /// Waits between tries while the hub hasn't left it: about 10 s in all.
  static let waits: [TimeInterval] = [0.5, 0.5, 1, 1, 2, 2, 3]

  /// A ring waits about 2 s: it's late if it waits for its picture.
  static let ringWaits: [TimeInterval] = [0.5, 0.5, 1]
}
