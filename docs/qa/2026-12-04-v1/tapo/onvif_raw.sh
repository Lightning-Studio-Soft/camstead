#!/usr/bin/env bash
# What a real camera says over ONVIF and RTSP, raw (README here): device
# information, services, profiles and their stream links, the encoders,
# sound, PTZ and presets, and the event topics (RTSP: through the hub).
# Reads only: nothing is set, moved or sounded. Holding the camera's lock,
# from the repository root:
#   app/tool/lock.sh tapo bash -c 'set -a; . ~/.config/camstead/tapo.env; set +a; exec "$0" "$@"' \
#     docs/qa/2026-12-04-v1/tapo/onvif_raw.sh <host> <private out dir>
# TAPO_CAM_USER and TAPO_CAM_PASS come from the environment: the password
# reaches sha1sum and curl on stdin only. The first signed call is
# GetDeviceInformation; if it's refused the script stops (one try).
set -u
HOST=${1:?host}
OUT=${2:?private out dir}
mkdir -p "$OUT"
U=${TAPO_CAM_USER:?}
P=${TAPO_CAM_PASS:?}
for t in sha1sum xxd base64 curl; do command -v "$t" > /dev/null || { echo "no $t: nothing sent"; exit 1; }; done
DEV=http://$HOST:2020/onvif/device_service
# Signed with the camera's own clock (GetSystemDateAndTime needs no login), as the driver does.
utc=$(printf '<?xml version="1.0" encoding="UTF-8"?><s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope"><s:Body><GetSystemDateAndTime xmlns="http://www.onvif.org/ver10/device/wsdl"/></s:Body></s:Envelope>' |
  curl -sS --max-time 5 -H 'Content-Type: application/soap+xml' --data-binary @- "$DEV" | grep -oE 'UTCDateTime>.*</[a-z0-9]*:UTCDateTime' | grep -oE '>[0-9]+<' | tr -d '<>' | tr '\n' ' ')
read -r hh mi ss yy mo dd <<< "$utc"
[ -n "${dd:-}" ] || { echo "no camera clock: nothing signed"; exit 1; }
SKEW=$(( $(date -u -d "$yy-$mo-$dd $hh:$mi:$ss" +%s) - $(date -u +%s) ))
echo "camera clock: ${SKEW} s from this machine's"
wsse() {
  local nonce created digest
  nonce=$(head -c 16 /dev/urandom | base64)
  created=$(date -u -d "@$(( $(date -u +%s) + SKEW ))" +%Y-%m-%dT%H:%M:%S.000Z)
  digest=$( { printf '%s' "$nonce" | base64 -d; printf '%s%s' "$created" "$P"; } | sha1sum | cut -d" " -f1 | xxd -r -p | base64)
  printf '<s:Header><wsse:Security xmlns:wsse="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd" xmlns:wsu="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd"><wsse:UsernameToken><wsse:Username>%s</wsse:Username><wsse:Password Type="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest">%s</wsse:Password><wsse:Nonce EncodingType="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary">%s</wsse:Nonce><wsu:Created>%s</wsu:Created></wsse:UsernameToken></wsse:Security></s:Header>' "$U" "$digest" "$nonce" "$created"
}
call() { # name url body
  printf '<?xml version="1.0" encoding="UTF-8"?><s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:tds="http://www.onvif.org/ver10/device/wsdl" xmlns:trt="http://www.onvif.org/ver10/media/wsdl" xmlns:tr2="http://www.onvif.org/ver20/media/wsdl" xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl" xmlns:tev="http://www.onvif.org/ver10/events/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema" xmlns:timg="http://www.onvif.org/ver20/imaging/wsdl">%s<s:Body>%s</s:Body></s:Envelope>' "$(wsse)" "$3" |
    curl -sS --max-time 10 -H 'Content-Type: application/soap+xml' --data-binary @- "$2" > "$OUT/$1.xml"
  sed 's/></>\n</g' "$OUT/$1.xml" > "$OUT/$1.txt"
}
call GetDeviceInformation "$DEV" '<tds:GetDeviceInformation/>'
if grep -q NotAuthorized "$OUT/GetDeviceInformation.xml" || ! grep -q GetDeviceInformationResponse "$OUT/GetDeviceInformation.xml"; then
  echo "GetDeviceInformation refused or failed: stopping (one try)"; exit 1
fi
grep -oE '<tds:(Manufacturer|Model|FirmwareVersion|HardwareId)>[^<]*' "$OUT/GetDeviceInformation.xml" | sed 's/<tds://; s/>/: /'
call GetServices "$DEV" '<tds:GetServices><tds:IncludeCapability>false</tds:IncludeCapability></tds:GetServices>'
SERVICES=$(grep -oE "<tds:Namespace>[^<]*|<tds:XAddr>[^<]*" "$OUT/GetServices.xml" | sed "s/<tds:[A-Za-z]*>//" | paste - -)
echo "services:"; printf "%s\n" "$SERVICES" | sed -E "s#http://[0-9.]+:#http://<cam>:#"
url() { printf "%s\n" "$SERVICES" | grep -F "$1" | cut -f2 | head -1; }
MEDIA=$(url 'ver10/media/wsdl'); MEDIA2=$(url 'ver20/media/wsdl'); PTZ=$(url 'ver20/ptz/wsdl'); EV=$(url 'ver10/events/wsdl'); IMG=$(url 'ver20/imaging/wsdl')
MEDIA=${MEDIA:-$DEV}; PTZ=${PTZ:-$DEV}; EV=${EV:-$DEV}
call GetCapabilities "$DEV" '<tds:GetCapabilities><tds:Category>All</tds:Category></tds:GetCapabilities>'
call GetScopes "$DEV" '<tds:GetScopes/>'
echo "scopes: $(grep -oE 'onvif://www.onvif.org/[^<]*' "$OUT/GetScopes.xml" | grep -viE 'mac|serial' | tr '\n' ' ')"
call GetProfiles "$MEDIA" '<trt:GetProfiles/>'
profiles=$(grep -oE '<trt:Profiles [^>]*token="[^"]*"' "$OUT/GetProfiles.xml" | grep -oE 'token="[^"]*"' | cut -d'"' -f2)
echo "profiles: $(echo $profiles)"
grep -oE '<tt:(Name|Encoding|Width|Height|FrameRateLimit|BitrateLimit|GovLength|H264Profile|SampleRate|Bitrate)>[^<]*' "$OUT/GetProfiles.xml" | sed 's/<tt://; s/>/=/' | tr '\n' ' '; echo
for t in $profiles; do
  call "GetStreamUri-$t" "$MEDIA" "<trt:GetStreamUri><trt:StreamSetup><tt:Stream>RTP-Unicast</tt:Stream><tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></trt:StreamSetup><trt:ProfileToken>$t</trt:ProfileToken></trt:GetStreamUri>"
  echo "stream $t: $(grep -oE '<tt:Uri>[^<]*' "$OUT/GetStreamUri-$t.xml" | sed -E 's#<tt:Uri>rtsp://[^/]*#rtsp://<cam>#')"
  call "GetSnapshotUri-$t" "$MEDIA" "<trt:GetSnapshotUri><trt:ProfileToken>$t</trt:ProfileToken></trt:GetSnapshotUri>"
  echo "snapshot $t: $(grep -oE '<tt:Uri>[^<]*|<SOAP-ENV:Text[^<]*' "$OUT/GetSnapshotUri-$t.xml" | sed -E 's#<tt:Uri>http://[^/]*#http://<cam>#')"
done
first=$(echo "$profiles" | head -1)
for c in GetAudioSources GetAudioOutputs GetAudioEncoderConfigurations GetAudioOutputConfigurations GetAudioDecoderConfigurations GetVideoSources; do
  call "$c" "$MEDIA" "<trt:$c/>"; echo "$c: $(grep -oE '<tt:(Encoding|SampleRate|Bitrate|OutputLevel)>[^<]*|token="[^"]*"|<SOAP-ENV:Text[^<]*|<env:Text[^<]*' "$OUT/$c.xml" | sed 's/<tt://; s/>/=/' | tr '\n' ' ')"
done
call GetVideoEncoderConfigurationOptions "$MEDIA" "<trt:GetVideoEncoderConfigurationOptions><trt:ProfileToken>$first</trt:ProfileToken></trt:GetVideoEncoderConfigurationOptions>"
echo "video encoder options: $(grep -oE '<tt:(H264|H265|JPEG|MPEG4)>|<tt:H264ProfilesSupported>[^<]*' "$OUT/GetVideoEncoderConfigurationOptions.xml" | sort -u | tr '\n' ' ')"
if [ -n "$MEDIA2" ]; then
  call M2-GetProfiles "$MEDIA2" '<tr2:GetProfiles><tr2:Type>All</tr2:Type></tr2:GetProfiles>'
  echo "media2 profiles: $(grep -oE '<tt:Encoding>[^<]*' "$OUT/M2-GetProfiles.xml" | tr '\n' ' ')"
  call M2-GetVideoEncoderConfigurationOptions "$MEDIA2" '<tr2:GetVideoEncoderConfigurationOptions/>'
  echo "media2 encoder options: $(grep -oE '<tt:Encoding>[^<]*' "$OUT/M2-GetVideoEncoderConfigurationOptions.xml" | sort -u | tr '\n' ' ')"
else echo "media2: not offered"; fi
call GetNodes "$PTZ" '<tptz:GetNodes/>'
echo "ptz nodes: $(grep -oE '<tt:(MaximumNumberOfPresets|HomeSupported)>[^<]*|<tt:URI>[^<]*' "$OUT/GetNodes.xml" | sed 's/<tt://; s/>/=/' | tr '\n' ' ')$(grep -oE '<SOAP-ENV:Text[^<]*' "$OUT/GetNodes.xml")"
call GetConfigurations "$PTZ" '<tptz:GetConfigurations/>'
call GetPresets "$PTZ" "<tptz:GetPresets><tptz:ProfileToken>$first</tptz:ProfileToken></tptz:GetPresets>"
echo "ptz presets: $(grep -oE '<tt:Name>[^<]*|token="[^"]*"' "$OUT/GetPresets.xml" | tr '\n' ' ')$(grep -oE '<SOAP-ENV:Text[^<]*' "$OUT/GetPresets.xml")"
call GetEventProperties "$EV" '<tev:GetEventProperties/>'
echo "event topics:"; sed 's/></>\n</g' "$OUT/GetEventProperties.xml" | grep -oE '^<tns1:[A-Za-z]+|^<tnsmx?:[A-Za-z]+|^<[a-z0-9]+:[A-Z][A-Za-z]+ wstop:topic="true"' | head -40 | tr '\n' ' '; echo
echo "event topic names: $(grep -oE 'wstop:topic="true"' -c "$OUT/GetEventProperties.xml") leaf topics; Name attrs: $(grep -oE 'Name="[A-Za-z]+"' "$OUT/GetEventProperties.xml" | sort -u | tr '\n' ' ')"
[ -n "$IMG" ] && echo "imaging: $IMG" | sed -E 's#http://[0-9.]+:#http://<cam>:#'
# NUDGE=<seconds>: a scene change for motion detection, with no one in the
# room: the picture's brightness moved for that long through ONVIF's
# imaging service, then put back as it was and read back (the camera's
# own setting, reversible). Nothing else is set.
if [ -n "${NUDGE:-}" ] && [ -n "$IMG" ]; then
  src=$(grep -oE '<tt:VideoSourceConfiguration [^>]*|<tt:SourceToken>[^<]*' "$OUT/GetProfiles.xml" | grep -oE 'SourceToken>[^<]*' | head -1 | cut -d'>' -f2)
  call GetImagingSettings "$IMG" "<timg:GetImagingSettings><timg:VideoSourceToken>$src</timg:VideoSourceToken></timg:GetImagingSettings>"
  b=$(grep -oE '<tt:Brightness>[^<]*' "$OUT/GetImagingSettings.xml" | head -1 | cut -d'>' -f2)
  [ -n "$b" ] || { echo "no brightness to move: nothing set"; exit 0; }
  to=$(awk -v b="$b" 'BEGIN { print (b > 50) ? 0 : 100 }')
  set_b() { call "SetImagingSettings-$1" "$IMG" "<timg:SetImagingSettings><timg:VideoSourceToken>$src</timg:VideoSourceToken><timg:ImagingSettings><tt:Brightness>$1</tt:Brightness></timg:ImagingSettings><timg:ForcePersistence>false</timg:ForcePersistence></timg:SetImagingSettings>"; grep -q SetImagingSettingsResponse "$OUT/SetImagingSettings-$1.xml"; }
  echo "nudge: brightness $b -> $to at $(date -u +%T)"
  set_b "$to" && echo "set" || echo "refused: $(grep -oE 'Value>[^<]*' "$OUT/SetImagingSettings-$to.xml" | tr '\n' ' ')"
  sleep "$NUDGE"
  set_b "$b" && echo "back to $b at $(date -u +%T)" || echo "PUT BACK FAILED: $(grep -oE 'Value>[^<]*' "$OUT/SetImagingSettings-$b.xml" | tr '\n' ' ')"
  call GetImagingSettings-after "$IMG" "<timg:GetImagingSettings><timg:VideoSourceToken>$src</timg:VideoSourceToken></timg:GetImagingSettings>"
  diff <(sed 's/></>\n</g' "$OUT/GetImagingSettings.xml" | grep '<tt:') <(sed 's/></>\n</g' "$OUT/GetImagingSettings-after.xml" | grep '<tt:') > /dev/null &&
    echo "imaging settings read back identical" || echo "IMAGING SETTINGS DIFFER after the nudge"
fi
# REBOOT=1: the camera restarts (ONVIF's SystemReboot; no setting changes),
# for the hub's reconnect. The time it was asked is printed.
if [ -n "${REBOOT:-}" ]; then
  call SystemReboot "$DEV" '<tds:SystemReboot/>'
  echo "reboot asked at $(date -u +%T): $(grep -oE '<tds:Message>[^<]*|Value>[^<]*' "$OUT/SystemReboot.xml" | tr '\n' ' ')"
fi
