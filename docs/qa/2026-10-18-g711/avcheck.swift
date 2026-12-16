// What AVFoundation makes of a file's sound (ADR 0050 QA, device_qa.sh mac):
// is the asset playable, which audio format, whether Photos takes it (iOS),
// and the decoded sound (AVAssetReader to 16 kHz 16-bit PCM): its length,
// level, the test pattern's 1 kHz beeps (how many, how far apart) and its
// 440 Hz bed. macOS: `swiftc -O -o avcheck avcheck.swift`; the iOS
// Simulator: `xcrun -sdk iphonesimulator swiftc -O -target
// arm64-apple-ios17.0-simulator avcheck.swift -o avcheck-sim`, run with
// `xcrun simctl spawn <udid> avcheck-sim <file>...`.
import AVFoundation
import Foundation

func goertzel(_ x: [Float], _ rate: Double, _ hz: Double) -> Double {
    let k = 2 * cos(2 * Double.pi * hz / rate)
    var s1 = 0.0, s2 = 0.0
    for v in x { let s0 = Double(v) + k * s1 - s2; s2 = s1; s1 = s0 }
    let p = s1 * s1 + s2 * s2 - k * s1 * s2
    return sqrt(max(p, 0)) / Double(x.count) * 2
}

let sem = DispatchSemaphore(value: 0)
Task {
    for path in CommandLine.arguments.dropFirst() {
        let asset = AVURLAsset(url: URL(fileURLWithPath: path))
        var line = "\((path as NSString).lastPathComponent):"
        do {
            let playable = try await asset.load(.isPlayable)
            let duration = try await asset.load(.duration).seconds
            line += " playable=\(playable) duration=\(String(format: "%.3f", duration))"
            let tracks = try await asset.loadTracks(withMediaType: .audio)
            guard let track = tracks.first else { print(line + " no audio track"); continue }
            let fds = try await track.load(.formatDescriptions)
            for fd in fds {
                let sub = CMFormatDescriptionGetMediaSubType(fd)
                let cc = String(bytes: [24, 16, 8, 0].map { UInt8((sub >> $0) & 0xff) }, encoding: .ascii) ?? "?"
                let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(fd)?.pointee
                line += " format=\(cc) rate=\(asbd?.mSampleRate ?? 0) ch=\(asbd?.mChannelsPerFrame ?? 0)"
            }
            let trackPlayable = try await track.load(.isPlayable)
            line += " trackPlayable=\(trackPlayable)"
            #if os(iOS)
            // What Photos takes ("Download" saves clips to it).
            line += " photosCompatible=\(try await asset.load(.isCompatibleWithSavedPhotosAlbum))"
            #endif
            let reader = try AVAssetReader(asset: asset)
            let out = AVAssetReaderTrackOutput(track: track, outputSettings: [
                AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 16,
                AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false,
                AVSampleRateKey: 16000, AVNumberOfChannelsKey: 1,
            ])
            reader.add(out)
            guard reader.startReading() else { print(line + " reader failed: \(String(describing: reader.error))"); continue }
            var pcm: [Float] = []
            while let sb = out.copyNextSampleBuffer() {
                if let bb = CMSampleBufferGetDataBuffer(sb) {
                    var len = 0
                    var ptr: UnsafeMutablePointer<CChar>?
                    CMBlockBufferGetDataPointer(bb, atOffset: 0, lengthAtOffsetOut: nil, totalLengthOut: &len, dataPointerOut: &ptr)
                    if let p = ptr {
                        p.withMemoryRebound(to: Int16.self, capacity: len / 2) { s in
                            for i in 0..<(len / 2) { pcm.append(Float(s[i]) / 32768) }
                        }
                    }
                }
            }
            let rms = sqrt(pcm.map { Double($0 * $0) }.reduce(0, +) / Double(max(pcm.count, 1)))
            // 20 ms windows: the beeps (1 kHz at 0.5 for 100 ms, every 2 s)
            // and the bed (440 Hz at 0.05) between them.
            var beeps: [Double] = [], bed: [Double] = [], inBeep = false
            var i = 0
            while i + 320 <= pcm.count {
                let w = Array(pcm[i..<(i + 320)])
                let k = goertzel(w, 16000, 1000)
                if k > 0.25 {
                    if !inBeep { beeps.append(Double(i) / 16000) }
                    inBeep = true
                } else {
                    inBeep = false
                    if k < 0.01 { bed.append(goertzel(w, 16000, 440)) }
                }
                i += 320
            }
            bed.sort()
            let gaps = zip(beeps.dropFirst(), beeps).map { $0 - $1 }
            line += String(format: " decoded=%.3fs status=%d rms=%.4f beeps=%d (every %.2f-%.2f s) bed440=%.4f (median of %d windows)",
                           Double(pcm.count) / 16000, reader.status.rawValue, rms, beeps.count,
                           gaps.min() ?? 0, gaps.max() ?? 0, bed.isEmpty ? 0 : bed[bed.count / 2], bed.count)
        } catch {
            line += " error \(error)"
        }
        print(line)
    }
    sem.signal()
}
sem.wait()
