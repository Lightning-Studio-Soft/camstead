import Flutter
import Foundation
import MatterSupport

/// `camstead/matter` (ADR 0102; `lib/features/cameras/data/apple_matter.dart`):
/// Add camera → Matter on iOS pairs through Apple's MatterSupport sheet,
/// as App Store guideline 2.5.17 asks. `support` says whether this iPhone
/// has it (iOS 16.1); `pair` writes the hub for the Matter extension
/// (`ios/Matter`), runs `MatterAddDeviceRequest.perform()` and answers with
/// what the extension left (`contracts/fixtures/matter/ios_results.json`).
/// MatterSupport is weak-linked: the app still runs on iOS 15.
final class MatterPairingPlugin: NSObject, FlutterPlugin {
  static func register(with registrar: FlutterPluginRegistrar) {
    let channel = FlutterMethodChannel(
      name: "camstead/matter", binaryMessenger: registrar.messenger())
    registrar.addMethodCallDelegate(MatterPairingPlugin(), channel: channel)
    // A pairing the app didn't see end (it was closed): nothing to keep.
    KeychainHandoffStore.fromBundle()?.clear()
  }

  func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    switch call.method {
    case "support":
      result(Self.support())
    case "pair":
      guard let args = call.arguments as? [String: Any],
        let json = args["target"] as? String,
        let data = json.data(using: .utf8),
        let target = MatterTarget.parse(data)
      else {
        result(FlutterError(code: "bad_target", message: "no hub to pair with", details: nil))
        return
      }
      Task { @MainActor in result(await Self.pair(target, data)) }
    default:
      result(FlutterMethodNotImplemented)
    }
  }

  /// `supported`, `old` (below iOS 16.1) or `unavailable` (the framework
  /// says it can't run here, iOS 17's `isSupported`).
  static func support() -> String {
    guard #available(iOS 16.1, *) else { return "old" }
    if #available(iOS 17.0, *), !MatterAddDeviceRequest.isSupported { return "unavailable" }
    return KeychainHandoffStore.fromBundle() == nil ? "unavailable" : "supported"
  }

  /// The extension's answer, or `cancelled` / `failed` when it left none.
  @MainActor
  static func pair(_ target: MatterTarget, _ raw: Data) async -> String {
    guard #available(iOS 16.1, *), let store = KeychainHandoffStore.fromBundle() else {
      return reply(["v": 1, "outcome": "unsupported"])
    }
    store.clear()
    // The token stays in the shared group only while the sheet is up.
    defer { store.clear() }
    guard store.write(.target, raw) else {
      return reply(failed("handoff", "the keychain refused the hand-off"))
    }
    let home = target.home.isEmpty ? "Camstead" : target.home
    let request = MatterAddDeviceRequest(
      topology: .init(ecosystemName: "Camstead", homes: [.init(displayName: home)]))
    var thrown: Error?
    do {
      try await request.perform()
    } catch {
      thrown = error
    }
    if let data = store.read(.result), MatterOutcome.parse(data) != nil {
      return String(decoding: data, as: UTF8.self)
    }
    guard let e = thrown else { return reply(failed("no_result", "the extension left nothing")) }
    if e is CancellationError { return reply(["v": 1, "outcome": "cancelled"]) }
    let ns = e as NSError
    // HomeKit's "operation cancelled" (HMError 23): the owner closed the sheet.
    if ns.domain == "HMErrorDomain" && ns.code == 23 { return reply(["v": 1, "outcome": "cancelled"]) }
    return reply(failed("apple_failed", "\(ns.domain) \(ns.code)"))
  }

  private static func failed(_ code: String, _ message: String) -> [String: Any] {
    ["v": 1, "outcome": "failed", "status": 0, "error": ["code": code, "message": message]]
  }

  private static func reply(_ j: [String: Any]) -> String {
    let d = (try? JSONSerialization.data(withJSONObject: j, options: [.sortedKeys])) ?? Data()
    return String(decoding: d, as: UTF8.self)
  }
}
