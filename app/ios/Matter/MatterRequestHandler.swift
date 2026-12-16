import MatterSupport
import os

/// Camstead's Matter extension (ADR 0102; App Store guideline 2.5.17):
/// iOS launches it in its own process when the app calls
/// `MatterAddDeviceRequest.perform()`. Apple's sheet finds or scans the
/// camera, checks its attestation, joins it to the network and opens a
/// commissioning window; [commissionDevice] then gives Camstead's hub the
/// window's onboarding payload, and the hub joins the camera to Camstead's
/// own fabric (ADR 0063) before this returns, as MatterSupport expects.
final class MatterRequestHandler: MatterAddDeviceExtensionRequestHandler {
  private let log = Logger(subsystem: "com.mycamstead.app.Matter", category: "pairing")
  private let store = KeychainHandoffStore.fromBundle()

  enum Failure: Error {
    /// The app wrote no hub to reach (it always does before `perform()`).
    case noTarget
    /// The hub answered with an error, or no answer came.
    case notAdded
  }

  /// Apple's own attestation has run; the hub doesn't check the DCL
  /// either (ADR 0063), and the camera's own ecosystem set it up.
  override func validateDeviceCredential(
    _ deviceCredential: MatterAddDeviceExtensionRequestHandler.DeviceCredential
  ) async throws {}

  /// Cameras are on Wi-Fi or Ethernet (ADR 0063): the phone's own network.
  override func selectWiFiNetwork(
    from wifiScanResults: [MatterAddDeviceExtensionRequestHandler.WiFiScanResult]
  ) async throws
    -> MatterAddDeviceExtensionRequestHandler.WiFiNetworkAssociation
  {
    .defaultSystemNetwork
  }

  override func selectThreadNetwork(
    from threadScanResults: [MatterAddDeviceExtensionRequestHandler.ThreadScanResult]
  ) async throws
    -> MatterAddDeviceExtensionRequestHandler.ThreadNetworkAssociation
  {
    .defaultSystemNetwork
  }

  /// Camstead has no rooms: no picker.
  override func rooms(in home: MatterAddDeviceRequest.Home?) async -> [MatterAddDeviceRequest.Room] {
    []
  }

  override func commissionDevice(
    in home: MatterAddDeviceRequest.Home?, onboardingPayload: String, commissioningID: UUID
  ) async throws {
    guard let store, let data = store.read(.target), let target = MatterTarget.parse(data) else {
      log.error("no hub to hand the camera to")
      throw Failure.noTarget
    }
    // The camera's address, when this phone sees it; the hub looks for it
    // itself otherwise.
    var host: String?
    if let code = MatterPayload.setupCode(onboardingPayload),
      let d = MatterPayload.discriminator(code)
    {
      host = await MatterBrowse.find(d)
    }
    log.info("handing the camera to the hub (found on the network: \(host != nil, privacy: .public))")
    let outcome = await MatterCommission.run(
      payload: onboardingPayload, target: target, host: host, transport: HubLink())
    _ = store.write(.result, outcome.data)
    log.info("hub: \(outcome.logLine, privacy: .public)")
    if !outcome.done { throw Failure.notAdded }
  }

  /// The name chosen in Apple's sheet: the app renames the camera to it.
  override func configureDevice(named name: String, in room: MatterAddDeviceRequest.Room?) async {
    guard let store, let data = store.read(.result), let outcome = MatterOutcome.parse(data) else {
      return
    }
    _ = store.write(.result, outcome.named(name).data)
  }
}
