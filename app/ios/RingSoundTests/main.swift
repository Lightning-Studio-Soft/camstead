import AVFoundation
import Foundation

// The ring sound's conversion (ios/Runner/RingSound.swift, ADR 0119): what
// iOS will ring with. On the Mac: tool/test_ring_sound.sh.

var failures = 0
func check(_ ok: Bool, _ what: String) {
  print(ok ? "ok   \(what)" : "FAIL \(what)")
  if !ok { failures += 1 }
}

let work = URL(fileURLWithPath: CommandLine.arguments[1])
let sounds = work.appendingPathComponent("Sounds", isDirectory: true)
try! FileManager.default.createDirectory(at: sounds, withIntermediateDirectories: true)

/// A tone of [seconds] in [name] (its extension picks the file type).
func tone(
  _ name: String, seconds: Double, rate: Double = 44_100, channels: AVAudioChannelCount = 2,
  settings extra: [String: Any] = [:]
) -> URL {
  let url = work.appendingPathComponent(name)
  var settings: [String: Any] = [
    AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: rate,
    AVNumberOfChannelsKey: channels, AVLinearPCMBitDepthKey: 16,
    AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false,
  ]
  settings.merge(extra) { _, new in new }
  let file = try! AVAudioFile(
    forWriting: url, settings: settings, commonFormat: .pcmFormatFloat32, interleaved: false)
  let format = file.processingFormat
  let total = AVAudioFrameCount(seconds * rate)
  let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: total)!
  buffer.frameLength = total
  for ch in 0..<Int(format.channelCount) {
    let data = buffer.floatChannelData![ch]
    for i in 0..<Int(total) { data[i] = Float(0.3 * sin(2 * Double.pi * 440 * Double(i) / rate)) }
  }
  try! file.write(from: buffer)
  return url
}

/// What iOS will play: 16-bit linear PCM in a CAF, under 30 s.
func isRingable(_ url: URL) -> (ok: Bool, seconds: Double, channels: UInt32) {
  guard let file = try? AVAudioFile(forReading: url) else { return (false, 0, 0) }
  let d = file.fileFormat.streamDescription.pointee
  let seconds = Double(file.length) / file.fileFormat.sampleRate
  let ok =
    url.pathExtension == "caf" && d.mFormatID == kAudioFormatLinearPCM
    && d.mBitsPerChannel == 16 && (d.mFormatFlags & kAudioFormatFlagIsFloat) == 0
    && seconds < 30
  return (ok, seconds, d.mChannelsPerFrame)
}

// A short WAV: kept whole.
let short = try! RingSound.prepare(tone("chime.wav", seconds: 3), into: sounds)
check(!short.trimmed && abs(short.seconds - 3) < 0.01, "a 3 s sound is kept whole")
let shortFile = isRingable(short.url)
check(shortFile.ok && abs(shortFile.seconds - 3) < 0.01, "as 16-bit PCM CAF")
check(short.url.deletingLastPathComponent().path == sounds.path, "in the Sounds folder")
check(RingSound.isOurName(short.url.lastPathComponent), "named camstead-ring-<id>.caf")
check(short.url.lastPathComponent == "camstead-ring-\(short.id).caf", "after its id")
let again = try! RingSound.prepare(work.appendingPathComponent("chime.wav"), into: sounds)
check(again.id == short.id, "the same file, the same id")

// A long one: its first 29 s.
let long = try! RingSound.prepare(tone("song.aiff", seconds: 40), into: sounds)
check(long.trimmed, "a 40 s sound is trimmed")
check(abs(long.seconds - RingSound.maxSeconds) < 0.01, "to 29 s")
let longFile = isRingable(long.url)
check(longFile.ok && abs(longFile.seconds - 29) < 0.01, "and iOS can ring with it (under 30 s)")
check(long.id != short.id, "another sound, another id")

// Compressed: AAC in an M4A, decoded.
let aac = tone(
  "voice.m4a", seconds: 31, rate: 44_100, channels: 1,
  settings: [AVFormatIDKey: kAudioFormatMPEG4AAC, AVEncoderBitRateKey: 64_000])
let fromAac = try! RingSound.prepare(aac, into: sounds)
let aacFile = isRingable(fromAac.url)
check(aacFile.ok && aacFile.channels == 1, "AAC becomes mono 16-bit PCM CAF")
check(fromAac.trimmed && aacFile.seconds <= 29.01, "a 31 s AAC is trimmed")

// More than two channels: the first two.
var layout = AudioChannelLayout()
layout.mChannelLayoutTag = kAudioChannelLayoutTag_MPEG_5_1_A
let surround = try! RingSound.prepare(
  tone(
    "surround.caf", seconds: 2, rate: 48_000, channels: 6,
    settings: [
      AVChannelLayoutKey: Data(bytes: &layout, count: MemoryLayout<AudioChannelLayout>.size)
    ]), into: sounds)
check(isRingable(surround.url).channels == 2, "six channels become two")

// What isn't sound.
let text = work.appendingPathComponent("notes.mp3")
try! Data("not a sound at all".utf8).write(to: text)
let empty = work.appendingPathComponent("empty.wav")
try! Data().write(to: empty)
for bad in [text, empty, work.appendingPathComponent("missing.wav")] {
  do {
    _ = try RingSound.prepare(bad, into: sounds)
    check(false, "refuses \(bad.lastPathComponent)")
  } catch RingSound.Failure.unsupported {
    check(true, "refuses \(bad.lastPathComponent)")
  } catch {
    check(false, "refuses \(bad.lastPathComponent) as unsupported (\(error))")
  }
}
let left = (try? FileManager.default.contentsOfDirectory(atPath: sounds.path)) ?? []
check(left.allSatisfy(RingSound.isOurName), "no half-made files left: \(left)")

check(!RingSound.isOurName("../camstead-ring-0a1b2c3d.caf"), "a path isn't our name")

print(failures == 0 ? "all passed" : "\(failures) failed")
exit(failures == 0 ? 0 : 1)
