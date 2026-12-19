#!/usr/bin/env bash
# Riffmaster -> PCSX2 setup wizard.
# Collects what Irori needs to configure the guitar automatically: the guitar's
# USB identity and a working PCSX2 guitar mapping. Writes riffmaster-report.txt
# in the current directory. Read-only apart from that file.
#
# Runs in Git Bash, WSL, or Linux. Run it where PCSX2 and the guitar live.
set -uo pipefail

TOTAL_STAGES=4
STAGE=0
REPORT="$PWD/riffmaster-report.txt"

if [[ -t 1 ]]; then B=$'\e[1m' D=$'\e[2m' G=$'\e[32m' Y=$'\e[33m' R=$'\e[31m' N=$'\e[0m'; else B= D= G= Y= R= N=; fi

stage()   { STAGE=$((STAGE + 1)); printf '\n%s[%d/%d] %s%s\n' "$B" "$STAGE" "$TOTAL_STAGES" "$1" "$N"; }
say()     { printf '%s\n' "$*"; }
warn()    { printf '%s%s%s\n' "$Y" "$*" "$N"; }
die()     { printf '%s%s%s\n' "$R" "$*" "$N" >&2; exit 1; }
pause()   { read -r -p "${1:-Press Enter to continue}... " _; }
confirm() { local a; read -r -p "$1 [y/N] " a; [[ $a =~ ^[Yy] ]]; }
ask()     { local a; read -r -p "$2${3:+ [$3]}: " a; printf -v "$1" '%s' "${a:-${3:-}}"; }
choose()  { # choose VAR "prompt" option...
  local var=$1 prompt=$2 i n; shift 2
  local -a opts=("$@")
  say "$prompt"
  for i in "${!opts[@]}"; do say "  $((i + 1))) ${opts[$i]}"; done
  while true; do
    read -r -p "Choose 1-${#opts[@]}: " n
    if [[ $n =~ ^[0-9]+$ ]] && ((n >= 1 && n <= ${#opts[@]})); then
      printf -v "$var" '%s' "${opts[$((n - 1))]}"
      return
    fi
  done
}

# ---------------------------------------------------------------- host ----
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) HOST=windows ;;
  Linux) if grep -qi microsoft /proc/version 2>/dev/null; then HOST=wsl; else HOST=linux; fi ;;
  *) die "Unsupported OS: $(uname -s). Run this on Windows (Git Bash), WSL or Linux." ;;
esac

powershell_bin() { command -v pwsh.exe || command -v powershell.exe; }

# Windows path -> path this shell can read.
to_posix() {
  if command -v cygpath >/dev/null; then cygpath -u "$1"
  elif command -v wslpath >/dev/null; then wslpath -u "$1"
  else printf '%s' "$1"; fi
}

# USB/HID devices present right now, one per line.
usb_snapshot() {
  case $HOST in
    linux)
      local d v p n
      for d in /sys/bus/usb/devices/*; do
        [[ -r $d/idVendor ]] || continue
        v=$(<"$d/idVendor"); p=$(<"$d/idProduct")
        n=$(cat "$d/product" 2>/dev/null || true)
        printf '%s:%s %s\n' "$v" "$p" "$n"
      done ;;
    windows | wsl)
      local ps; ps=$(powershell_bin) || die "PowerShell not found on PATH."
      "$ps" -NoProfile -Command "Get-PnpDevice -PresentOnly | Where-Object { \$_.InstanceId -match 'VID[_&]' } | ForEach-Object { \$_.InstanceId + ' | ' + \$_.FriendlyName }" | tr -d '\r' ;;
  esac
}

# ------------------------------------------------------------- stage 1 ----
say "${B}Riffmaster setup for PCSX2${N}  ${D}(host: $HOST)${N}"
say "Takes about five minutes. Nothing is changed except the report file."
[[ $HOST == wsl ]] && warn "WSL can't see USB devices itself; the Windows side is queried instead. Use the Windows PCSX2 install."

stage "Find the guitar"
say "Unplug the guitar and its dongle, or turn it off if it's Bluetooth."
pause "Press Enter once it is disconnected"
before=$(usb_snapshot | sort -u)
say "Now connect it (plug in, or pair), and press a fret to wake it. Wait a few seconds."
pause "Press Enter once it is connected"
after=$(usb_snapshot | sort -u)
GUITAR=$(comm -13 <(printf '%s\n' "$before") <(printf '%s\n' "$after") | sed '/^$/d')
if [[ -z $GUITAR ]]; then
  warn "No new device appeared."
  say "Bluetooth guitars only show up once paired, and some need a second try."
  ask GUITAR "Type the vendor:product ID if you know it, or leave empty to skip" ""
else
  say "${G}New devices:${N}"
  printf '  %s\n' "$GUITAR"
fi

choose CONNECTION "How is the guitar connected?" "Wired USB" "Wireless USB dongle" "Bluetooth"
choose MODE "Which mode is it in?" "PS4/PS5" "Switch/PC" "Not sure"
ask GAMES "Which PS2 games will you play (e.g. Guitar Hero III, Rock Band 2)" ""

# ------------------------------------------------------------- stage 2 ----
stage "Find the PCSX2 settings file"
candidates=()
add() { [[ -f $1 ]] && candidates+=("$1"); }
if [[ $HOST != windows ]]; then
  add "${XDG_CONFIG_HOME:-$HOME/.config}/PCSX2/inis/PCSX2.ini"
  add "$HOME/.var/app/net.pcsx2.PCSX2/config/PCSX2/inis/PCSX2.ini"
fi
if [[ $HOST == windows || $HOST == wsl ]]; then
  ps=$(powershell_bin) || die "PowerShell not found on PATH."
  docs=$("$ps" -NoProfile -Command '[Environment]::GetFolderPath("MyDocuments")' | tr -d '\r')
  [[ -n $docs ]] && add "$(to_posix "$docs")/PCSX2/inis/PCSX2.ini"
fi

INI=
if ((${#candidates[@]} == 1)); then
  INI=${candidates[0]}
  say "Found: $INI"
elif ((${#candidates[@]} > 1)); then
  choose INI "Several PCSX2 settings files found:" "${candidates[@]}"
fi
while [[ ! -f $INI ]]; do
  warn "Couldn't find PCSX2.ini automatically."
  say "If Irori installed PCSX2 for you, look for an 'inis' folder inside its install."
  ask INI "Full path to PCSX2.ini" ""
  INI=${INI//\\//}
  [[ $INI =~ ^[A-Za-z]:/ ]] && INI=$(to_posix "$INI")
done

# ------------------------------------------------------------- stage 3 ----
stage "Map the guitar in PCSX2 by hand, once"
say "In PCSX2: Settings > Controllers."
say "  1. Under Controller Port 1, set the type to Guitar."
say "  2. Click each control and press the matching input on the guitar:"
say "     strum up/down, all five frets, whammy bar, tilt, Start, Select."
say "  3. Close PCSX2 completely so the settings are saved."
say "(Used a different port? You'll be asked below.)"
pause "Press Enter once PCSX2 is closed"

pad_section() { # file, section name
  awk -v s="[$2]" '{ sub(/\r$/, "") } $0 == s { p = 1; print; next } /^\[/ { p = 0 } p && NF' "$1"
}

while true; do
  ask PORT "Which controller port did you set up" "1"
  PAD=$(pad_section "$INI" "Pad$PORT")
  if grep -qx 'Type = Guitar' <<<"$PAD"; then
    say "${G}Found a guitar mapping in [Pad$PORT]:${N}"
    printf '%s\n' "$PAD" | sed 's/^/  /'
    break
  fi
  warn "[Pad$PORT] isn't set to Guitar in $INI."
  confirm "Try again after fixing it in PCSX2?" || { PAD=${PAD:-"(no guitar mapping found)"}; break; }
  pause "Press Enter once PCSX2 is closed again"
done

# ------------------------------------------------------------- stage 4 ----
stage "Write the report"
{
  say "Riffmaster report $(date -u +%Y-%m-%dT%H:%MZ)"
  say "host: $HOST"
  say "connection: $CONNECTION"
  say "mode: $MODE"
  say "games: ${GAMES:-"(not given)"}"
  say ""
  say "new devices:"
  printf '%s\n' "${GUITAR:-"(none detected)"}"
  say ""
  say "pcsx2 ini: ${INI/#$HOME/\~}"
  say ""
  printf '%s\n' "$PAD"
} >"$REPORT"

say "${G}Done.${N} Report: $REPORT"
say "Paste its contents back to Claude."
say ""
cat "$REPORT"
