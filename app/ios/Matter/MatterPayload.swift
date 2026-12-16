import Foundation

/// The onboarding payload MatterSupport hands the extension
/// (`commissionDevice`'s `onboardingPayload`, ADR 0102): a Matter setup
/// code as the spec writes it, the 11- or 21-digit manual code or a QR
/// code's `MT:` text. Read with the app's rules
/// (`AddCameraCubit.setupCodeText`) and the hub's (`camstead_matter::code`,
/// which also checks the Verhoeff digit). A one-time secret: never logged
/// or kept beyond the hand-off.
enum MatterPayload {
  /// The code as the hub takes it (`matterCode`): digits without spaces or
  /// dashes, or `MT:` and the QR text; nil for anything else.
  static func setupCode(_ raw: String) -> String? {
    let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    if s.count > 3, s.prefix(3).uppercased() == "MT:" {
      let body = String(s.dropFirst(3))
      let allowed = Set("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ.-*")
      return body.allSatisfy(allowed.contains) ? "MT:" + body : nil
    }
    let digits = s.filter { !" -".contains($0) }
    guard digits.allSatisfy(\.isASCII), digits.allSatisfy(\.isNumber) else { return nil }
    return digits.count == 11 || digits.count == 21 ? digits : nil
  }

  /// Which part of the camera's discriminator a code carries.
  enum Discriminator: Equatable {
    /// A QR code's whole 12 bits.
    case long(UInt16)
    /// A manual code's upper 4 bits.
    case short(UInt8)

    /// Whether a commissionable camera advertising `long` (its `D` TXT
    /// record) is the one this code names.
    func matches(_ long: UInt16) -> Bool {
      switch self {
      case .long(let d): return d == long
      case .short(let s): return UInt16(s) == long >> 8
      }
    }
  }

  /// The discriminator of a code [setupCode] accepted, or nil.
  static func discriminator(_ code: String) -> Discriminator? {
    if code.hasPrefix("MT:") { return qrDiscriminator(String(code.dropFirst(3))) }
    let d = code.compactMap(\.wholeNumberValue)
    guard d.count == 11 || d.count == 21 else { return nil }
    // Matter core spec 5.1.4.1: the first digit holds the short
    // discriminator's top two bits, the next five its lower two over the
    // passcode's low 14.
    let first = d[0]
    let chunk2 = d[1...5].reduce(0) { $0 * 10 + $1 }
    guard first <= 7, chunk2 < 1 << 16 else { return nil }
    return .short(UInt8(((first & 0x3) << 2) | (chunk2 >> 14)))
  }

  private static let base38 = Array("0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-.")

  /// The QR payload's bits (spec 5.1.3): version 3, vendor 16, product
  /// 16, flow 2, rendezvous 8, then the 12-bit discriminator, LSB first.
  private static func qrDiscriminator(_ text: String) -> Discriminator? {
    let body = Array(text.split(separator: "*", omittingEmptySubsequences: false).first ?? "")
    var bytes: [UInt8] = []
    var i = 0
    while i < body.count {
      let n = min(5, body.count - i)
      guard n != 1 && n != 3 else { return nil }
      var v: UInt32 = 0
      for c in body[i..<(i + n)].reversed() {
        guard let k = base38.firstIndex(of: c) else { return nil }
        v = v * 38 + UInt32(k)
      }
      for _ in 0..<[2: 1, 4: 2, 5: 3][n]! {
        bytes.append(UInt8(v & 0xFF))
        v >>= 8
      }
      i += n
    }
    guard bytes.count >= 11 else { return nil }
    var disc: UInt16 = 0
    for k in 0..<12 {
      let bit = 45 + k
      if bytes[bit / 8] >> (bit % 8) & 1 == 1 { disc |= 1 << k }
    }
    return .long(disc)
  }

  /// Whether a `_matterc._udp` record's TXT ([txt]) is a camera with an
  /// open window for [discriminator]: its `D` matches and `CM` isn't 0.
  static func matches(txt: [String: String], _ discriminator: Discriminator) -> Bool {
    guard let raw = txt["D"], let d = UInt16(raw), d < 4096 else { return false }
    if let cm = txt["CM"], cm == "0" { return false }
    return discriminator.matches(d)
  }
}
