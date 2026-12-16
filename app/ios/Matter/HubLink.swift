import CryptoKit
import Foundation
import Security

/// The extension's HTTPS client for the hub (contracts/hub-api.md →
/// Transport and security): no root CA is trusted, only a certificate
/// whose base64url(SHA-256(DER)) is the pin from pairing, so the handshake
/// fails before the request and its token are sent. The same rule as the
/// app's `pinnedHttpClient`.
final class HubLink: NSObject, HubTransport, URLSessionDelegate {
  /// `GET /v1/hub`: a hub on the home network answers at once.
  var probeTimeout: TimeInterval = 3
  /// `POST /v1/cameras`: the hub finds and commissions the camera first
  /// (the app waits 60 s; Matter's window stays open about 5 minutes).
  var addTimeout: TimeInterval = 120

  private let pins = PinBox()
  private lazy var session: URLSession = {
    let c = URLSessionConfiguration.ephemeral
    c.urlCache = nil
    c.httpCookieStorage = nil
    c.waitsForConnectivity = false
    c.requestCachePolicy = .reloadIgnoringLocalCacheData
    return URLSession(configuration: c, delegate: self, delegateQueue: nil)
  }()

  /// base64url (no padding) of SHA-256 over the certificate's DER bytes.
  static func fingerprint(_ der: Data) -> String {
    Data(SHA256.hash(data: der)).base64EncodedString()
      .replacingOccurrences(of: "+", with: "-")
      .replacingOccurrences(of: "/", with: "_")
      .replacingOccurrences(of: "=", with: "")
  }

  /// Whether [der] is the pinned certificate, in constant time over the
  /// fingerprint.
  static func matches(_ der: Data, pin: String) -> Bool {
    let a = Array(fingerprint(der).utf8)
    let b = Array(pin.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: "=", with: "").utf8)
    guard a.count == b.count else { return false }
    return zip(a, b).reduce(UInt8(0)) { $0 | ($1.0 ^ $1.1) } == 0
  }

  func reachable(_ base: URL, pin: String) async -> Bool {
    var r = URLRequest(url: base.appendingPathComponent("v1/hub"))
    r.timeoutInterval = probeTimeout
    pins.set(base, pin)
    guard let (_, response) = try? await session.data(for: r),
      let http = response as? HTTPURLResponse
    else { return false }
    return http.statusCode == 200
  }

  func addCamera(_ base: URL, pin: String, token: String, body: Data) async -> HubAnswer {
    var r = URLRequest(url: base.appendingPathComponent("v1/cameras"))
    r.httpMethod = "POST"
    r.timeoutInterval = addTimeout
    r.setValue("application/json", forHTTPHeaderField: "Content-Type")
    r.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
    r.httpBody = body
    pins.set(base, pin)
    do {
      let (data, response) = try await session.data(for: r)
      guard let http = response as? HTTPURLResponse else { return .lost }
      return .answered(status: http.statusCode, body: data)
    } catch let e as URLError {
      return Self.nothingSent(e) ? .unreachable : .lost
    } catch {
      return .lost
    }
  }

  /// URL errors that come before any byte of the request leaves: no
  /// connection, or the pin refused (the delegate cancels the handshake).
  static func nothingSent(_ e: URLError) -> Bool {
    switch e.code {
    case .cannotConnectToHost, .cannotFindHost, .dnsLookupFailed, .notConnectedToInternet,
      .cancelled, .secureConnectionFailed, .serverCertificateUntrusted,
      .serverCertificateHasBadDate, .serverCertificateNotYetValid,
      .serverCertificateHasUnknownRoot, .clientCertificateRejected, .appTransportSecurityRequiresSecureConnection:
      return true
    default:
      return false
    }
  }

  func urlSession(
    _ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
  ) {
    let space = challenge.protectionSpace
    guard space.authenticationMethod == NSURLAuthenticationMethodServerTrust,
      let trust = space.serverTrust,
      let pin = pins.get(host: space.host, port: space.port),
      let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate],
      let leaf = chain.first,
      Self.matches(SecCertificateCopyData(leaf) as Data, pin: pin)
    else {
      completionHandler(.cancelAuthenticationChallenge, nil)
      return
    }
    completionHandler(.useCredential, URLCredential(trust: trust))
  }
}

/// Each address's pin, read on URLSession's delegate queue.
private final class PinBox: @unchecked Sendable {
  private let lock = NSLock()
  private var pins: [String: String] = [:]

  private static func key(_ host: String, _ port: Int) -> String {
    "\(host.trimmingCharacters(in: CharacterSet(charactersIn: "[]")).lowercased()):\(port)"
  }

  func set(_ base: URL, _ pin: String) {
    guard let host = base.host else { return }
    lock.lock()
    pins[Self.key(host, base.port ?? 443)] = pin
    lock.unlock()
  }

  func get(host: String, port: Int) -> String? {
    lock.lock()
    defer { lock.unlock() }
    return pins[Self.key(host, port)]
  }
}
