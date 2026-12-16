#!/usr/bin/env bash
# The QA's mail and FTP servers on a Mac on the camera's LAN (the camera
# must reach them; an isolated sandbox namespace takes no inbound connections):
#   docs/qa/2026-10-17-email-ftp/mac_sinks.sh start|stop|log|fetch <private dir>
#
# MAC (user@mac-host, required) runs, from ~/camstead-ftp-qa (its own
# folder, nothing else on the Mac is touched), with the Mac's own python3:
# - SMTP, plain with STARTTLS offered:  :18925
# - SMTPS (TLS from the first byte):    :18965
# - FTP with explicit TLS (AUTH TLS):   :18921, passive 18930-18939
# Test logins only: SINK_EXPECT_PASS is the password the camera is given,
# so the logs say whether it matched, never what it was.
set -euo pipefail
CMD=${1:?start, stop, log or fetch}
MAC=${MAC:?set MAC=user@mac-host}
MAC_IP=${MAC#*@}
DIR=camstead-ftp-qa
HERE=$(cd "$(dirname "$0")" && pwd)
PASS=${SINK_EXPECT_PASS:-qa-pass-1234}
ssh_mac() { ssh -o BatchMode=yes -o ConnectTimeout=10 "$MAC" "$@"; }
case "$CMD" in
  start)
    ssh_mac "rm -rf ~/$DIR/run && mkdir -p ~/$DIR/run"
    scp -q -o BatchMode=yes "$HERE/sinks.py" "$MAC:$DIR/sinks.py"
    ssh_mac "cd ~/$DIR/run && umask 077 &&
      openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=$MAC_IP -addext subjectAltName=IP:$MAC_IP -keyout key.pem -out cert.pem 2> /dev/null &&
      export SINK_EXPECT_PASS='$PASS' &&
      (nohup python3 -I ../sinks.py smtp 0.0.0.0 18925 mail --tls cert.pem key.pem > smtp.log 2>&1 &) &&
      (nohup python3 -I ../sinks.py smtp 0.0.0.0 18965 mail-tls --tls cert.pem key.pem --implicit > smtps.log 2>&1 &) &&
      (nohup python3 -I ../sinks.py ftp 0.0.0.0 18921 ftp --tls cert.pem key.pem --passive-ip $MAC_IP --passive-ports 18930-18939 > ftp.log 2>&1 &)"
    sleep 2
    ssh_mac "cat ~/$DIR/run/*.log"
    ;;
  stop)
    ssh_mac "pkill -f 'sinks.py (smtp|ftp) 0.0.0.0' || true"
    ;;
  log)
    ssh_mac "cd ~/$DIR/run && tail -n ${LINES:-40} smtp.log smtps.log ftp.log"
    ;;
  fetch)
    OUT=${2:?a private dir}
    case "$OUT" in *private*) ;; *) echo "mails and uploads hold camera pictures: only into a private/ folder" >&2; exit 1 ;; esac
    mkdir -p "$OUT"
    ssh_mac "cd ~/$DIR/run && tar -cf - --exclude key.pem ." | tar -xf - -C "$OUT"
    ;;
  clean)
    ssh_mac "pkill -f 'sinks.py (smtp|ftp) 0.0.0.0' || true; rm -rf ~/$DIR"
    ;;
esac
