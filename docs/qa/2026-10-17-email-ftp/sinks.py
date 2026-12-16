#!/usr/bin/env python3
"""Throwaway mail and FTP servers for the email and FTP QA (README here).

Standard library only, Python 3.9 or later (the build Mac has 3.9):

    sinks.py smtp <bind host> <port> <out dir> [--tls cert.pem key.pem] [--implicit]
    sinks.py ftp  <bind host> <port> <out dir> --tls cert.pem key.pem [--passive-ip IP] [--passive-ports 30000-30009]

- smtp: takes any login and every message, and keeps each one as
  <out>/mail-<n>.eml. --tls offers STARTTLS; --implicit speaks TLS from the
  first byte (SMTPS, port 465 style). It logs the envelope, the subject and
  each attachment's name, type and size.
- ftp: explicit TLS (AUTH TLS) on both channels when the client asks (and
  plain FTP when it doesn't), passive mode, any login; files land under
  <out>/files/ with the folders the client made.

Logins are never printed. Set SINK_EXPECT_PASS to have each login logged as
"password matches: true/false" instead (test passwords only).
Stop either with Ctrl-C (or kill); nothing runs after it.
"""

import base64
import email
import email.policy
import os
import socket
import socketserver
import ssl
import sys
import threading
import time

LOCK = threading.Lock()


def log(line):
    with LOCK:
        sys.stdout.write("%s %s\n" % (time.strftime("%H:%M:%S"), line))
        sys.stdout.flush()


def password_note(password):
    expect = os.environ.get("SINK_EXPECT_PASS")
    if expect is None:
        return "password %d chars" % len(password)
    return "password matches: %s" % ("true" if password == expect else "false")


def tls_context(cert, key):
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(cert, key)
    return ctx


class Lines:
    """CRLF lines over a socket that may become TLS half way."""

    def __init__(self, sock):
        self.sock = sock
        self.buf = b""

    def readline(self, limit=1 << 20):
        while b"\n" not in self.buf:
            chunk = self.sock.recv(65536)
            if not chunk:
                return None
            self.buf += chunk
            if len(self.buf) > limit:
                return None
        line, self.buf = self.buf.split(b"\n", 1)
        return line.rstrip(b"\r")

    def send(self, text):
        self.sock.sendall(text.encode() + b"\r\n")


# ---- SMTP ------------------------------------------------------------------


class Smtp(socketserver.BaseRequestHandler):
    def handle(self):
        cfg = self.server.cfg
        peer = "%s:%s" % self.client_address
        sock = self.request
        if cfg["implicit"]:
            sock = cfg["ctx"].wrap_socket(sock, server_side=True)
        io = Lines(sock)
        log("smtp %s connected%s" % (peer, " (TLS)" if cfg["implicit"] else ""))
        io.send("220 camstead-qa ESMTP sink")
        sender, rcpts, tls = None, [], cfg["implicit"]
        while True:
            line = io.readline()
            if line is None:
                break
            text = line.decode("utf-8", "replace")
            verb = text.split(" ", 1)[0].upper()
            if verb in ("EHLO", "HELO"):
                log("smtp %s %s" % (peer, text[:80]))
                if verb == "HELO":
                    io.send("250 camstead-qa")
                    continue
                caps = ["250-camstead-qa", "250-8BITMIME", "250-SIZE 52428800"]
                if cfg["ctx"] and not tls:
                    caps.append("250-STARTTLS")
                caps.append("250 AUTH PLAIN LOGIN")
                for c in caps:
                    io.send(c)
            elif verb == "STARTTLS" and cfg["ctx"] and not tls:
                io.send("220 go ahead")
                sock = cfg["ctx"].wrap_socket(sock, server_side=True)
                io = Lines(sock)
                tls = True
                log("smtp %s STARTTLS done" % peer)
            elif verb == "AUTH":
                parts = text.split(" ")
                mech = parts[1].upper() if len(parts) > 1 else ""
                user, password = "", ""
                if mech == "PLAIN":
                    blob = parts[2] if len(parts) > 2 else None
                    if blob is None:
                        io.send("334 ")
                        blob = (io.readline() or b"").decode()
                    raw = base64.b64decode(blob + "==")
                    fields = raw.split(b"\0")
                    user = fields[1].decode("utf-8", "replace") if len(fields) > 2 else ""
                    password = fields[2].decode("utf-8", "replace") if len(fields) > 2 else ""
                elif mech == "LOGIN":

                    if len(parts) > 2:
                        user = base64.b64decode(parts[2] + "==").decode("utf-8", "replace")
                    else:
                        io.send("334 VXNlcm5hbWU6")
                        user = base64.b64decode((io.readline() or b"") + b"==").decode("utf-8", "replace")
                    io.send("334 UGFzc3dvcmQ6")
                    password = base64.b64decode((io.readline() or b"") + b"==").decode("utf-8", "replace")
                log("smtp %s AUTH %s user %d chars, %s, over %s" % (
                    peer, mech, len(user), password_note(password), "TLS" if tls else "plain"))
                io.send("235 2.7.0 accepted")
            elif verb == "MAIL":
                sender, rcpts = text[10:].strip(), []
                io.send("250 ok")
            elif verb == "RCPT":
                rcpts.append(text[8:].strip())
                io.send("250 ok")
            elif verb == "DATA":
                io.send("354 end with <CRLF>.<CRLF>")
                body = []
                while True:
                    l = io.readline(limit=64 << 20)
                    if l is None:
                        return
                    if l == b".":
                        break
                    body.append(l[1:] if l.startswith(b"..") else l)
                raw = b"\r\n".join(body) + b"\r\n"
                self.server.count += 1
                path = os.path.join(cfg["out"], "mail-%d.eml" % self.server.count)
                with open(path, "wb") as f:
                    f.write(raw)
                describe(peer, sender, rcpts, raw, path)
                io.send("250 2.0.0 kept")
            elif verb == "RSET":
                sender, rcpts = None, []
                io.send("250 ok")
            elif verb == "NOOP":
                io.send("250 ok")
            elif verb == "QUIT":
                io.send("221 bye")
                break
            else:
                io.send("502 not here")
        log("smtp %s closed" % peer)


def describe(peer, sender, rcpts, raw, path):
    msg = email.message_from_bytes(raw, policy=email.policy.default)
    parts = []
    for part in msg.walk():
        if part.is_multipart():
            continue
        name = part.get_filename()
        payload = part.get_payload(decode=True) or b""
        kind = part.get_content_type()
        if name or not kind.startswith("text/"):
            parts.append("%s %s %d bytes" % (name or "(unnamed)", kind, len(payload)))
    log("smtp %s mail from %s to %s, subject %r, attachments: %s -> %s" % (
        peer, sender, ",".join(rcpts), str(msg.get("Subject", "")), "; ".join(parts) or "none",
        os.path.basename(path)))


# ---- FTP -------------------------------------------------------------------


class Ftp(socketserver.BaseRequestHandler):
    def handle(self):
        cfg = self.server.cfg
        peer = "%s:%s" % self.client_address
        sock = self.request
        io = Lines(sock)
        root = os.path.join(cfg["out"], "files")
        cwd = "/"
        tls, protect, pasv, user, rename_from = False, False, None, "", ""
        log("ftp %s connected" % peer)
        io.send("220 camstead-qa FTP sink")

        def real(path):
            joined = os.path.normpath(os.path.join(cwd, path)) if not path.startswith("/") else os.path.normpath(path)
            if not joined.startswith("/"):
                joined = "/" + joined
            return joined, os.path.join(root, joined.lstrip("/"))

        def data_conn():
            if pasv is None:
                return None
            pasv.settimeout(20)
            try:
                conn, _ = pasv.accept()
            except OSError:
                return None
            finally:
                pasv.close()
            if protect:
                conn = cfg["ctx"].wrap_socket(conn, server_side=True)
            return conn

        def finish(conn):
            # A TLS client waits for our close_notify.
            if isinstance(conn, ssl.SSLSocket):
                try:
                    conn = conn.unwrap()
                except (OSError, ValueError):
                    pass
            conn.close()

        while True:
            line = io.readline()
            if line is None:
                break
            text = line.decode("utf-8", "replace")
            verb, _, arg = text.partition(" ")
            verb = verb.upper()
            log("ftp %s %s" % (peer, verb + " ***" if verb in ("PASS", "USER") else text[:200]))
            if verb == "AUTH" and arg.upper() in ("TLS", "SSL") and cfg["ctx"]:
                io.send("234 go ahead")
                sock = cfg["ctx"].wrap_socket(sock, server_side=True)
                io = Lines(sock)
                tls = True
            elif verb == "PBSZ":
                io.send("200 PBSZ=0")
            elif verb == "PROT":
                protect = arg.upper() == "P"
                io.send("200 protection %s" % ("private" if protect else "clear"))
            elif verb == "USER":
                io.send("331 password please")
                user = arg
            elif verb == "PASS":
                log("ftp %s login user %d chars, %s, over %s" % (peer, len(user), password_note(arg), "TLS" if tls else "plain"))
                io.send("230 logged in")
            elif verb == "SYST":
                io.send("215 UNIX Type: L8")
            elif verb == "FEAT":
                io.send("211-Features:")
                for f in ("AUTH TLS", "PBSZ", "PROT", "PASV", "EPSV", "SIZE", "UTF8"):
                    io.send(" " + f)
                io.send("211 End")
            elif verb == "OPTS":
                io.send("200 ok")
            elif verb in ("PWD", "XPWD"):
                io.send('257 "%s"' % cwd)
            elif verb in ("CWD", "XCWD"):
                virt, path = real(arg)
                if os.path.isdir(path):
                    cwd = virt
                    io.send("250 ok")
                else:
                    io.send("550 no such folder")
            elif verb == "CDUP":
                cwd = os.path.dirname(cwd.rstrip("/")) or "/"
                io.send("250 ok")
            elif verb in ("MKD", "XMKD"):
                virt, path = real(arg)
                os.makedirs(path, exist_ok=True)
                io.send('257 "%s" made' % virt)
            elif verb == "TYPE":
                io.send("200 type %s" % arg)
            elif verb in ("PASV", "EPSV"):
                if pasv is not None:
                    pasv.close()
                pasv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
                pasv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                lo, hi = cfg["ports"]
                for p in range(lo, hi + 1):
                    try:
                        pasv.bind((cfg["bind"], p))
                        break
                    except OSError:
                        continue
                pasv.listen(1)
                port = pasv.getsockname()[1]
                if verb == "EPSV":
                    io.send("229 Entering Extended Passive Mode (|||%d|)" % port)
                else:
                    ip = cfg["passive_ip"].replace(".", ",")
                    io.send("227 Entering Passive Mode (%s,%d,%d)" % (ip, port >> 8, port & 255))
            elif verb in ("STOR", "APPE"):
                virt, path = real(arg)
                os.makedirs(os.path.dirname(path), exist_ok=True)
                io.send("150 send it")
                conn = data_conn()
                pasv = None
                if conn is None:
                    io.send("425 no data connection")
                    continue
                size = 0
                with open(path, "ab" if verb == "APPE" else "wb") as f:
                    while True:
                        chunk = conn.recv(65536)
                        if not chunk:
                            break
                        f.write(chunk)
                        size += len(chunk)
                finish(conn)
                log("ftp %s stored %s (%d bytes)" % (peer, virt, size))
                io.send("226 kept")
            elif verb in ("LIST", "NLST", "MLSD"):
                io.send("150 listing")
                conn = data_conn()
                pasv = None
                if conn is not None:
                    finish(conn)
                io.send("226 done")
            elif verb == "SIZE":
                _, path = real(arg)
                if os.path.isfile(path):
                    io.send("213 %d" % os.path.getsize(path))
                else:
                    io.send("550 no such file")
            elif verb == "DELE":
                _, path = real(arg)
                if os.path.isfile(path):
                    os.remove(path)
                io.send("250 deleted")
            elif verb == "RNFR":
                rename_from = real(arg)[1]
                io.send("350 ready")
            elif verb == "RNTO":
                try:
                    os.replace(rename_from, real(arg)[1])
                    io.send("250 renamed")
                except OSError:
                    io.send("550 can't")
            elif verb == "NOOP":
                io.send("200 ok")
            elif verb == "QUIT":
                io.send("221 bye")
                break
            else:
                io.send("502 not here")
        log("ftp %s closed" % peer)


class Server(socketserver.ThreadingMixIn, socketserver.TCPServer):
    allow_reuse_address = True
    daemon_threads = True


def main(argv):
    if len(argv) < 5 or argv[1] not in ("smtp", "ftp"):
        sys.exit(__doc__)
    mode, host, port, out = argv[1], argv[2], int(argv[3]), argv[4]
    opts = argv[5:]
    os.makedirs(out, exist_ok=True)
    ctx = None
    if "--tls" in opts:
        i = opts.index("--tls")
        ctx = tls_context(opts[i + 1], opts[i + 2])
    cfg = {"out": out, "ctx": ctx, "implicit": "--implicit" in opts, "bind": host}
    if mode == "ftp":
        ip = opts[opts.index("--passive-ip") + 1] if "--passive-ip" in opts else host
        ports = opts[opts.index("--passive-ports") + 1] if "--passive-ports" in opts else "30000-30009"
        lo, hi = ports.split("-")
        cfg.update({"passive_ip": ip, "ports": (int(lo), int(hi))})
    server = Server((host, port), Smtp if mode == "smtp" else Ftp)
    server.cfg = cfg
    server.count = 0
    log("%s sink listening on %s:%d%s" % (mode, host, port, " with TLS" if ctx else ""))
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main(sys.argv)
