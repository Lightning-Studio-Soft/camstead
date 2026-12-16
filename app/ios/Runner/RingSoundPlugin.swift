import AVFoundation
import AudioToolbox
import Flutter

/// `camstead/ring_sound` (lib/core/push/ring_sound.dart, ADR 0119): makes a
/// picked file into the ring's sound ([RingSound]) and plays the preview,
/// on this phone only.
final class RingSoundPlugin: NSObject, FlutterPlugin {
  private var player: AVAudioPlayer?

  static func register(with registrar: FlutterPluginRegistrar) {
    let channel = FlutterMethodChannel(
      name: "camstead/ring_sound", binaryMessenger: registrar.messenger())
    registrar.addMethodCallDelegate(RingSoundPlugin(), channel: channel)
  }

  func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    let args = call.arguments as? [String: Any] ?? [:]
    switch call.method {
    case "prepare":
      guard let source = args["source"] as? String else {
        result(FlutterError(code: "unsupported", message: nil, details: nil))
        return
      }
      DispatchQueue.global(qos: .userInitiated).async {
        let answer: Any
        do {
          let ready = try RingSound.prepare(
            URL(fileURLWithPath: source), into: RingSound.soundsDirectory())
          answer = [
            "path": ready.url.path, "file": ready.url.lastPathComponent, "id": ready.id,
            "seconds": ready.seconds, "trimmed": ready.trimmed,
          ]
        } catch RingSound.Failure.unsupported {
          answer = FlutterError(code: "unsupported", message: nil, details: nil)
        } catch {
          answer = FlutterError(code: "failed", message: nil, details: nil)
        }
        DispatchQueue.main.async { result(answer) }
      }
    case "play":
      stop()
      if let path = args["path"] as? String {
        let player = try? AVAudioPlayer(contentsOf: URL(fileURLWithPath: path))
        player?.play()
        self.player = player
      } else {
        // Default: iOS's alert sound, what a ring plays without a file.
        AudioServicesPlayAlertSound(SystemSoundID(1007))
      }
      result(nil)
    case "stop":
      stop()
      result(nil)
    default:
      result(FlutterMethodNotImplemented)
    }
  }

  private func stop() {
    player?.stop()
    player = nil
  }
}
