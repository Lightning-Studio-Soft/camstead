import Foundation
import Security

/// What the app and its Matter extension pass each other while Apple's
/// pairing sheet is up (ADR 0102). The extension runs in another process:
/// the app writes the hub to reach before `MatterAddDeviceRequest.perform()`,
/// the extension writes what happened, and the app reads it and clears both
/// once `perform()` returns. Keychain items in a group only Camstead's app
/// and its Matter extension can read (`$(AppIdentifierPrefix)com.mycamstead.shared`),
/// this device only. The shapes are `contracts/fixtures/matter/` (the app's
/// `apple_matter.dart` writes and reads the same).

/// The hub that takes the camera: a paired hub (its home-network and VPN
/// addresses) or the hub inside this app (Phone only: loopback).
struct MatterTarget: Equatable {
  let hubId: String
  /// The hub's name, the one home in Apple's sheet.
  let home: String
  /// `https://host:port` of each address to try, in order.
  let urls: [URL]
  /// The hub's certificate, pinned at pairing (base64url SHA-256 of DER).
  let pin: String
  /// This phone's device token on that hub (owner or admin).
  let token: String
  let phoneOnly: Bool

  static func parse(_ data: Data) -> MatterTarget? {
    guard let j = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
      j["v"] as? Int == 1,
      let hubId = j["hubId"] as? String, !hubId.isEmpty,
      let urls = j["urls"] as? [String],
      let pin = j["pin"] as? String, !pin.isEmpty,
      let token = j["token"] as? String, !token.isEmpty
    else { return nil }
    let parsed = urls.compactMap(URL.init(string:)).filter { $0.scheme == "https" && $0.host != nil }
    guard !parsed.isEmpty else { return nil }
    return MatterTarget(
      hubId: hubId, home: j["home"] as? String ?? "", urls: parsed, pin: pin, token: token,
      phoneOnly: j["phoneOnly"] as? Bool ?? false)
  }
}

/// What the extension tells the app.
enum MatterOutcome: Equatable {
  /// The hub took the camera: its answer (`Camera`, contracts/hub-api.md),
  /// and the name chosen in Apple's sheet, if any.
  case added(camera: Data, name: String?)
  /// No address of the hub answered, so nothing was sent: the app adds
  /// the camera with this code through its own link to the hub.
  case pending(code: String, name: String?)
  /// The hub answered with an error (`{"error":{"code","message"}}`).
  case failed(status: Int, code: String, message: String)
  /// The request went out but no answer came: never sent again (it may
  /// have run); the app looks at the cameras.
  case unknown

  /// Whether Apple's sheet should show this as done (`commissionDevice`
  /// returns) or as failed (it throws).
  var done: Bool {
    switch self {
    case .added, .pending: return true
    case .failed, .unknown: return false
    }
  }

  func named(_ name: String) -> MatterOutcome {
    let n = name.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !n.isEmpty else { return self }
    switch self {
    case .added(let camera, _): return .added(camera: camera, name: n)
    case .pending(let code, _): return .pending(code: code, name: n)
    default: return self
    }
  }

  var json: [String: Any] {
    var j: [String: Any] = ["v": 1]
    switch self {
    case .added(let camera, let name):
      j["outcome"] = "added"
      j["camera"] = (try? JSONSerialization.jsonObject(with: camera)) ?? [String: Any]()
      if let name { j["name"] = name }
    case .pending(let code, let name):
      j["outcome"] = "pending"
      j["code"] = code
      if let name { j["name"] = name }
    case .failed(let status, let code, let message):
      j["outcome"] = "failed"
      j["status"] = status
      j["error"] = ["code": code, "message": message]
    case .unknown:
      j["outcome"] = "unknown"
    }
    return j
  }

  var data: Data { (try? JSONSerialization.data(withJSONObject: json, options: [.sortedKeys])) ?? Data() }

  static func parse(_ data: Data) -> MatterOutcome? {
    guard let j = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
      j["v"] as? Int == 1
    else { return nil }
    let name = j["name"] as? String
    switch j["outcome"] as? String {
    case "added":
      guard let camera = j["camera"] as? [String: Any],
        let d = try? JSONSerialization.data(withJSONObject: camera, options: [.sortedKeys])
      else { return nil }
      return .added(camera: d, name: name)
    case "pending":
      guard let code = j["code"] as? String else { return nil }
      return .pending(code: code, name: name)
    case "failed":
      let e = j["error"] as? [String: Any]
      return .failed(
        status: j["status"] as? Int ?? 0, code: e?["code"] as? String ?? "internal",
        message: e?["message"] as? String ?? "")
    case "unknown": return .unknown
    default: return nil
    }
  }

  /// No secret in a log line: the outcome's kind and the hub's code only.
  var logLine: String {
    switch self {
    case .added: return "added"
    case .pending: return "pending"
    case .failed(let status, let code, _): return "failed \(status) \(code)"
    case .unknown: return "unknown"
    }
  }
}

/// Where the two sides leave their items.
protocol HandoffStore: AnyObject {
  func read(_ key: HandoffKey) -> Data?
  func write(_ key: HandoffKey, _ data: Data) -> Bool
  func delete(_ key: HandoffKey)
}

enum HandoffKey: String, CaseIterable {
  case target, result
}

extension HandoffStore {
  func clear() { HandoffKey.allCases.forEach(delete) }
}

/// The shared keychain group (`CamsteadMatterGroup` in each target's
/// Info.plist). Items are this-device-only and readable while unlocked:
/// the sheet is only up then.
final class KeychainHandoffStore: HandoffStore {
  static let service = "camstead.matter"
  let group: String

  init(group: String) { self.group = group }

  /// The group from the bundle's Info.plist, or nil when it's missing or
  /// unexpanded (a build with signing off).
  static func fromBundle(_ bundle: Bundle = .main) -> KeychainHandoffStore? {
    guard let g = bundle.object(forInfoDictionaryKey: "CamsteadMatterGroup") as? String,
      !g.isEmpty, !g.hasPrefix("$("), !g.hasPrefix(".")
    else { return nil }
    return KeychainHandoffStore(group: g)
  }

  private func base(_ key: HandoffKey) -> [CFString: Any] {
    [
      kSecClass: kSecClassGenericPassword,
      kSecAttrService: Self.service,
      kSecAttrAccount: key.rawValue,
      kSecAttrAccessGroup: group,
      kSecUseDataProtectionKeychain: true,
    ]
  }

  func read(_ key: HandoffKey) -> Data? {
    var q = base(key)
    q[kSecReturnData] = true
    q[kSecMatchLimit] = kSecMatchLimitOne
    var item: CFTypeRef?
    guard SecItemCopyMatching(q as CFDictionary, &item) == errSecSuccess else { return nil }
    return item as? Data
  }

  func write(_ key: HandoffKey, _ data: Data) -> Bool {
    delete(key)
    var q = base(key)
    q[kSecValueData] = data
    q[kSecAttrAccessible] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
    q[kSecAttrSynchronizable] = false
    return SecItemAdd(q as CFDictionary, nil) == errSecSuccess
  }

  func delete(_ key: HandoffKey) {
    SecItemDelete(base(key) as CFDictionary)
  }
}

/// For tests.
final class MemoryHandoffStore: HandoffStore {
  var items: [HandoffKey: Data] = [:]
  func read(_ key: HandoffKey) -> Data? { items[key] }
  func write(_ key: HandoffKey, _ data: Data) -> Bool {
    items[key] = data
    return true
  }
  func delete(_ key: HandoffKey) { items[key] = nil }
}

/// How a request to the hub ended.
enum HubAnswer: Equatable {
  /// Nothing reached the hub: no connection, or another certificate than
  /// the pinned one (the handshake fails before the request is sent).
  case unreachable
  case answered(status: Int, body: Data)
  /// The request may have been sent, and no answer came.
  case lost
}

/// The pinned HTTPS client (`HubLink` in the extension; fakes in tests).
protocol HubTransport {
  /// `GET /v1/hub` (no auth): whether the hub answers at [base] at all,
  /// and quickly. Nothing is changed, so a lost answer is just "no".
  func reachable(_ base: URL, pin: String) async -> Bool
  /// `POST /v1/cameras` with the device token.
  func addCamera(_ base: URL, pin: String, token: String, body: Data) async -> HubAnswer
}

/// The extension's part (ADR 0102): `commissionDevice` hands the code to
/// the target hub, which commissions the camera into Camstead's fabric
/// (ADR 0063, `matterCode`) before this returns, as MatterSupport expects.
enum MatterCommission {
  /// The add request (`fixtures/hub/add_camera_request_matter.json`):
  /// the `matter` preset, no login; [host] when the extension found the
  /// camera on the network, else empty and the hub looks for it.
  static func request(code: String, host: String?) -> Data {
    let j: [String: Any] = [
      "host": host ?? "", "username": "", "password": "", "preset": "matter", "matterCode": code,
    ]
    return (try? JSONSerialization.data(withJSONObject: j, options: [.sortedKeys])) ?? Data()
  }

  /// Tries each of the target's addresses until one answers `GET /v1/hub`,
  /// then adds the camera there, once. No address answering: `pending`
  /// (nothing was sent), for the app to finish when Apple's sheet closes.
  static func run(
    payload: String, target: MatterTarget, host: String?, transport: HubTransport
  ) async -> MatterOutcome {
    guard let code = MatterPayload.setupCode(payload) else {
      return .failed(status: 400, code: "bad_setup_code", message: "the onboarding payload doesn't read")
    }
    for base in target.urls {
      guard await transport.reachable(base, pin: target.pin) else { continue }
      let answer = await transport.addCamera(
        base, pin: target.pin, token: target.token, body: request(code: code, host: host))
      switch answer {
      case .answered(let status, let body) where (200..<300).contains(status):
        guard (try? JSONSerialization.jsonObject(with: body)) is [String: Any] else { return .unknown }
        return .added(camera: body, name: nil)
      case .answered(let status, let body):
        let e = (try? JSONSerialization.jsonObject(with: body) as? [String: Any])?["error"] as? [String: Any]
        return .failed(
          status: status, code: e?["code"] as? String ?? "internal",
          message: e?["message"] as? String ?? "")
      // The handshake failed after the hub answered GET: still nothing
      // sent, so the next address may try.
      case .unreachable: continue
      case .lost: return .unknown
      }
    }
    return .pending(code: code, name: nil)
  }
}
