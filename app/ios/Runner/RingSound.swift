import AVFoundation
import CryptoKit
import Foundation

/// A picked file made into a sound iOS will ring with (ADR 0119): iOS plays
/// its default instead of a sound of 30 s or more, or of any format but
/// linear PCM, IMA4, µ-law or a-law in aiff, wav or caf. So the first
/// [maxSeconds] are decoded to 16-bit linear PCM in a CAF, named after its
/// content (`camstead-ring-<8 hex>.caf`), in the app's `Library/Sounds`,
/// where iOS looks up the name the notification extension gives a ring.
/// Foundation and AVFoundation only: `tool/test_ring_sound.sh` runs it on
/// the Mac.
enum RingSound {
  /// Under iOS's 30 s, with room for rounding.
  static let maxSeconds: Double = 29
  static let prefix = "camstead-ring-"
  static let fileExtension = "caf"

  enum Failure: Error, Equatable {
    /// Nothing the phone can decode as sound.
    case unsupported
  }

  struct Prepared: Equatable {
    let url: URL
    /// The first 8 hex digits of the file's SHA-256.
    let id: String
    let seconds: Double
    /// It was longer, and only its first [maxSeconds] are kept.
    let trimmed: Bool
  }

  /// Where iOS looks up a notification sound by name, in the app's
  /// container.
  static func soundsDirectory() throws -> URL {
    let library = try FileManager.default.url(
      for: .libraryDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
    let dir = library.appendingPathComponent("Sounds", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
  }

  /// Only our own names: the share never carries a path.
  static func isOurName(_ name: String) -> Bool {
    guard name.hasPrefix(prefix), name.hasSuffix(".\(fileExtension)") else { return false }
    let hex = name.dropFirst(prefix.count).dropLast(fileExtension.count + 1)
    return hex.count == 8 && hex.allSatisfy { "0123456789abcdef".contains($0) }
  }

  /// Decodes [source]'s first [maxSeconds] into a CAF in [dir].
  static func prepare(
    _ source: URL, into dir: URL, maxSeconds: Double = maxSeconds
  ) throws -> Prepared {
    let input: AVAudioFile
    do {
      input = try AVAudioFile(forReading: source)
    } catch {
      throw Failure.unsupported
    }
    let inFormat = input.processingFormat
    let rate = inFormat.sampleRate
    guard rate > 0, inFormat.channelCount > 0, input.length > 0 else {
      throw Failure.unsupported
    }
    let channels = min(inFormat.channelCount, 2)
    guard
      let outFormat = AVAudioFormat(
        commonFormat: .pcmFormatFloat32, sampleRate: rate, channels: channels,
        interleaved: false)
    else { throw Failure.unsupported }
    let limit = AVAudioFramePosition(maxSeconds * rate)
    let tmp = dir.appendingPathComponent("\(prefix)\(UUID().uuidString).\(fileExtension)")
    defer { try? FileManager.default.removeItem(at: tmp) }
    var written: AVAudioFramePosition = 0
    var trimmed = false
    do {
      let output = try AVAudioFile(
        forWriting: tmp,
        settings: [
          AVFormatIDKey: kAudioFormatLinearPCM,
          AVSampleRateKey: rate,
          AVNumberOfChannelsKey: channels,
          AVLinearPCMBitDepthKey: 16,
          AVLinearPCMIsFloatKey: false,
          AVLinearPCMIsBigEndianKey: false,
          AVLinearPCMIsNonInterleaved: false,
        ],
        commonFormat: .pcmFormatFloat32, interleaved: false)
      let chunk: AVAudioFrameCount = 32_768
      guard let buffer = AVAudioPCMBuffer(pcmFormat: inFormat, frameCapacity: chunk),
        let out = AVAudioPCMBuffer(pcmFormat: outFormat, frameCapacity: chunk)
      else { throw Failure.unsupported }
      while written < limit {
        let want = AVAudioFrameCount(min(AVAudioFramePosition(chunk), limit - written))
        do {
          try input.read(into: buffer, frameCount: want)
        } catch {
          // A compressed file's length is an estimate: its end can come early.
          if written > 0 { break }
          throw error
        }
        let n = buffer.frameLength
        if n == 0 { break }
        // Mono and stereo as they are; more channels: the first two.
        for ch in 0..<Int(channels) {
          guard let from = buffer.floatChannelData?[ch], let to = out.floatChannelData?[ch]
          else { throw Failure.unsupported }
          to.update(from: from, count: Int(n))
        }
        out.frameLength = n
        try output.write(from: out)
        written += AVAudioFramePosition(n)
      }
      trimmed = written >= limit && input.framePosition < input.length
    } catch {
      throw Failure.unsupported
    }
    guard written > 0, let data = try? Data(contentsOf: tmp) else { throw Failure.unsupported }
    let id = SHA256.hash(data: data).prefix(4).map { String(format: "%02x", $0) }.joined()
    let url = dir.appendingPathComponent("\(prefix)\(id).\(fileExtension)")
    try? FileManager.default.removeItem(at: url)
    try FileManager.default.moveItem(at: tmp, to: url)
    return Prepared(url: url, id: id, seconds: Double(written) / rate, trimmed: trimmed)
  }
}
