// Sends one push straight to Apple's sandbox (no FCM), as the APNs key's
// owner: the QA path when Firebase can't reach APNs. Prints only the status.
//   swift apns_send.swift <AuthKey .p8> <key id> <team id> <device token file> <payload file>
import CryptoKit
import Foundation

let a = CommandLine.arguments
guard a.count == 6 else {
  print("usage: apns_send <p8> <key id> <team id> <token file> <payload file>")
  exit(2)
}
func b64url(_ d: Data) -> String {
  d.base64EncodedString().replacingOccurrences(of: "+", with: "-")
    .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
}
let key = try P256.Signing.PrivateKey(pemRepresentation: String(contentsOfFile: a[1], encoding: .utf8))
let header = b64url(Data(#"{"alg":"ES256","kid":"\#(a[2])"}"#.utf8))
let claims = b64url(Data(#"{"iss":"\#(a[3])","iat":\#(Int(Date().timeIntervalSince1970))}"#.utf8))
let signature = try key.signature(for: Data("\(header).\(claims)".utf8))
let jwt = "\(header).\(claims).\(b64url(signature.rawRepresentation))"
let token = try String(contentsOfFile: a[4], encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)

var request = URLRequest(url: URL(string: "https://api.sandbox.push.apple.com/3/device/\(token)")!)
request.httpMethod = "POST"
request.httpBody = try Data(contentsOf: URL(fileURLWithPath: a[5]))
for (k, v) in [
  "authorization": "bearer \(jwt)", "apns-topic": "com.mycamstead.app",
  "apns-push-type": "alert", "apns-priority": "10",
] { request.setValue(v, forHTTPHeaderField: k) }
let done = DispatchSemaphore(value: 0)
var code: Int32 = 1
URLSession.shared.dataTask(with: request) { data, response, error in
  let status = (response as? HTTPURLResponse)?.statusCode ?? 0
  print("APNs answered \(status) \(String(data: data ?? Data(), encoding: .utf8) ?? "") \(error.map { "\($0)" } ?? "")")
  if status == 200 { code = 0 }
  done.signal()
}.resume()
done.wait()
exit(code)
