/// A pasted stream link and the login it may carry (ADR 0052), split the
/// way the hub splits it (`camstead_rtsp::link`, the same cases in
/// `contracts/fixtures/links/splits.json`):
///
/// - `rtsp://user:pass@host:554/path` → the link without `user:pass@`;
/// - a login in the path or query (Xiongmai's
///   `/user=admin&password=…&channel=1`) → `{user}` and `{pass}` where the
///   values were, which the hub fills only for its RTSP client.
///
/// The app puts the login in its own fields, so a link the owner sees or
/// the hub keeps never holds a password.
class SplitLink {
  const SplitLink(this.url, {this.username, this.password});

  final String url;
  final String? username;
  final String? password;

  bool get hadLogin => username != null || password != null;

  @override
  String toString() =>
      'SplitLink($url, ${username ?? '-'}, ${password == null ? '-' : '***'})';
}

const _userKeys = {'user', 'username', 'usr', 'loginuse', 'account'};
const _passKeys = {'password', 'pwd', 'pass', 'passwd', 'loginpas'};

SplitLink splitLink(String raw) {
  var url = raw.trim();
  String? username;
  String? password;
  final scheme = url.indexOf('://');
  if (scheme >= 0) {
    final start = scheme + 3;
    final rest = url.substring(start);
    final end = rest.indexOf(RegExp('[/?#]'));
    final authority = end < 0 ? rest : rest.substring(0, end);
    final at = authority.lastIndexOf('@');
    if (at >= 0) {
      final info = authority.substring(0, at);
      final colon = info.indexOf(':');
      final u = colon < 0 ? info : info.substring(0, colon);
      final p = colon < 0 ? null : info.substring(colon + 1);
      username = _decode(u).isEmpty ? null : _decode(u);
      password = p == null ? null : _decode(p);
      url =
          url.substring(0, start) +
          authority.substring(at + 1) +
          (end < 0 ? '' : rest.substring(end));
    }
  }
  final templated = _templatePath(url);
  if (templated.$1 != null || templated.$2 != null) {
    url = templated.$3;
    username ??= templated.$1;
    password ??= templated.$2;
  }
  return SplitLink(url, username: username, password: password);
}

(String?, String?, String) _templatePath(String url) {
  final scheme = url.indexOf('://');
  if (scheme < 0) return (null, null, url);
  final start = scheme + 3;
  final firstSep = url.substring(start).indexOf(RegExp('[/?]'));
  if (firstSep < 0) return (null, null, url);
  final head = url.substring(0, start + firstSep);
  final tail = url.substring(start + firstSep);
  String? user;
  String? pass;
  final out = StringBuffer();
  final piece = StringBuffer();
  void flush() {
    final p = piece.toString();
    piece.clear();
    final eq = p.indexOf('=');
    if (eq > 0) {
      final key = p.substring(0, eq);
      final value = p.substring(eq + 1);
      final k = key.toLowerCase();
      if (_userKeys.contains(k) && value != '{user}') {
        user ??= _decode(value);
        out.write('$key={user}');
        return;
      }
      if (_passKeys.contains(k) && value != '{pass}') {
        pass ??= _decode(value);
        out.write('$key={pass}');
        return;
      }
    }
    out.write(p);
  }

  for (final c in tail.split('')) {
    if (c == '&' || c == '?' || c == '/' || c == '#') {
      flush();
      out.write(c);
    } else {
      piece.write(c);
    }
  }
  flush();
  return (user, pass, '$head$out');
}

/// Percent-decoded, or as it is when it isn't valid percent-encoding (a
/// lone `%` in a password).
String _decode(String s) {
  if (RegExp('%(?![0-9A-Fa-f]{2})').hasMatch(s)) return s;
  try {
    return Uri.decodeComponent(s);
  } on FormatException {
    return s;
  }
}
