#!/bin/sh
set -eu

repo=$(cd "$(dirname "$0")/../.." && pwd)
work="${TMPDIR:-/tmp}/stock-copilot-probe228"
bundle="$work/Probe228.app"
identity="${PROBE_SIGN_IDENTITY:-Developer ID Application: GIHWAN CHOI (SLVS4WF9U2)}"
label="dev.stockcopilot.probe228.sm"
plist_name="$label.plist"

build() {
  mode="$1"
  shift
  rm -rf "$bundle"
  mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Library/LaunchAgents"
  swiftc -O "$repo/docs/measurements/daemon-probe.swift" -o "$bundle/Contents/MacOS/daemon-probe" 2>/dev/null
  cat > "$bundle/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>dev.stockcopilot.probe228</string>
  <key>CFBundleName</key><string>Probe228</string>
  <key>CFBundleExecutable</key><string>daemon-probe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSUIElement</key><true/>
</dict></plist>
EOF
  args=""
  for word in "$mode" "$@"; do
    args="$args<string>$word</string>"
  done
  cat > "$bundle/Contents/Library/LaunchAgents/$plist_name" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$label</string>
  <key>BundleProgram</key><string>Contents/MacOS/daemon-probe</string>
  <key>ProgramArguments</key><array><string>daemon-probe</string>$args</array>
  <key>RunAtLoad</key><true/>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
  <key>StandardOutPath</key><string>$work/agent.log</string>
  <key>StandardErrorPath</key><string>$work/agent.log</string>
</dict></plist>
EOF
  codesign --force --options runtime -s "$identity" -i dev.stockcopilot.probe228 "$bundle"
  rm -f "$work/agent.log"
}

register() {
  "$bundle/Contents/MacOS/daemon-probe" sm "$plist_name" register
}

unregister() {
  if [ -x "$bundle/Contents/MacOS/daemon-probe" ]; then
    "$bundle/Contents/MacOS/daemon-probe" sm "$plist_name" unregister || true
  fi
}

case "${1:-}" in
  touchid)
    mkdir -p "$work"
    build la-evaluate "실측: 데몬이 직접 띄운 본인 확인 창"
    register
    echo "본인 확인 창이 뜨면 Touch ID 또는 암호로 승인하세요. 3분 안에 결과가 나옵니다."
    i=0
    while [ $i -lt 200 ] && ! grep -q "la-evaluate" "$work/agent.log" 2>/dev/null; do
      sleep 1
      i=$((i + 1))
    done
    cat "$work/agent.log" 2>/dev/null || echo "로그 없음"
    unregister
    ;;
  nap)
    mkdir -p "$work"
    build nap 30 "${2:-480}"
    register
    echo "측정 중: $work/agent.log (30초 간격, ${2:-480}분). 창을 띄우지 않고 평소처럼 쓰다가 끝나면 nap-result를 돌리세요."
    ;;
  nap-result)
    grep "nap-summary" "$work/agent.log" || tail -5 "$work/agent.log"
    awk '/nap-tick/ { split($6, kv, "="); if (kv[2] + 0 > 1.0) late++; n++ } END { printf "ticks=%d late_over_1s=%d\n", n, late }' "$work/agent.log"
    unregister
    ;;
  cleanup)
    unregister
    rm -rf "$work"
    ;;
  *)
    echo "사용: sh docs/measurements/daemon-probe-run.sh touchid | nap [분] | nap-result | cleanup"
    exit 2
    ;;
esac
