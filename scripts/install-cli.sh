#!/usr/bin/env bash
# Install to a user-owned directory. Never changes shell rc files or needs sudo.
set -euo pipefail
prefix="${MIY_INSTALL_DIR:-$HOME/.local/bin}"
source_binary=""
server=""
no_input=false
usage() {
  echo 'Usage: bash install-cli.sh [--from /path/to/miy] [--prefix ~/.local/bin] [--server URL] [--no-input]' >&2
}
while [ "$#" -gt 0 ]; do
  case "$1" in
    --prefix|--from|--server)
      if [ "$#" -lt 2 ] || [ -z "$2" ]; then usage; exit 2; fi
      case "$1" in
        --prefix) prefix="$2" ;;
        --from) source_binary="$2" ;;
        --server) server="$2" ;;
      esac
      shift 2 ;;
    --no-input) no_input=true; shift ;;
    *) usage; exit 2 ;;
  esac
done
# Keep PATH valid after changing directories, like the portal installer.
case "$prefix" in /*) ;; *) echo 'Install directory must be an absolute path.' >&2; exit 2 ;; esac
# Bash 3.2 on macOS can split a UTF-8 character between raw bytes and
# octal escapes in printf %q. Keep non-ASCII bytes together in single quotes.
miy_path_word() {
  local LC_ALL=C escaped_quote="'\\''"
  case "$1" in
    *:*|*[[:cntrl:]]*) return 1 ;;
    *[![:print:]]*) printf "'%s'" "${1//\'/$escaped_quote}" ;;
    *) printf '%q' "$1" ;;
  esac
}
path_word=$(miy_path_word "$prefix") || {
  echo 'Invalid install directory. Choose a path without colons or control characters.' >&2
  exit 2
}
# On macOS mv treats a destination directory as a request to place a file
# inside it, leaving the intended command unusable. Preserve unrelated paths.
if [ -L "$prefix/miy" ] || { [ -e "$prefix/miy" ] && { [ ! -f "$prefix/miy" ] || [ ! -x "$prefix/miy" ]; }; }; then
  echo 'Existing target is not a regular executable. Inspect it and move it aside before retrying, or choose another --prefix.' >&2
  exit 1
fi
installer_dir="$(cd "$(dirname "$0")" && pwd)"
if [ -z "$source_binary" ] && [ -f "$installer_dir/release.json" ] && [ -x "$installer_dir/miy" ]; then
  source_binary="$installer_dir/miy"
fi
if [ -z "$source_binary" ]; then
  root="$(cd "$(dirname "$0")/.." && pwd)"
  cargo="$(command -v cargo || true)"
  if [ -z "$cargo" ] && [ -x "$HOME/.cargo/bin/cargo" ]; then cargo="$HOME/.cargo/bin/cargo"; fi
  if [ -z "$cargo" ]; then echo 'Install Rust via https://rustup.rs first, or use --from with a prebuilt miy binary.' >&2; exit 1; fi
  (cd "$root" && "$cargo" build --release --locked --no-default-features -p miy)
  source_binary="$root/target/release/miy"
fi
[ -x "$source_binary" ] || { echo 'Source must be an executable miy binary for this OS/CPU.' >&2; exit 1; }
if [[ "$OSTYPE" = darwin* && "${MIY_INSTALL_ONLINE_SOURCE:-}" != "$source_binary" ]]; then
  # Signing status is distinct from the published SHA-256. Never change
  # Gatekeeper or quarantine settings, including on a developer build.
  if ! signature=$(/usr/bin/codesign --display --verbose=4 "$source_binary" 2>&1); then
    echo 'Mac signature unavailable. This file may be unsigned. Ask your administrator to verify its source and notarization.' >&2
  elif ! /usr/bin/codesign --verify --strict "$source_binary" >/dev/null 2>&1; then
    echo 'Mac signature verification failed. Stop and request an approved build from your administrator.' >&2
    exit 1
  elif [[ "$signature" = *"Signature=adhoc"* ]]; then
    echo 'This Mac build has an ad hoc signature, without Developer ID or notarization. If macOS blocks it, stop and request an approved build from your administrator.' >&2
  else
    echo 'Mac signature integrity checked. This installer does not check Apple notarization. If macOS blocks it, stop and contact your administrator.' >&2
  fi
fi
"$source_binary" --version
mkdir -p "$prefix"
temporary="$(mktemp "$prefix/.miy-install.XXXXXX")"
trap 'rm -f "$temporary"' EXIT
install -m 755 "$source_binary" "$temporary"
mv -f "$temporary" "$prefix/miy"
printf 'Installed: %s\n' "$prefix/miy"
printf 'For this terminal (Bash or Zsh): export PATH=%s:"$PATH"\n' "$path_word"
hash -r
selected="$(type -P miy || true)"
if [[ -n "$selected" && ( "$selected" != /* || ! "$selected" -ef "$prefix/miy" ) ]]; then
  echo 'Warning: another miy is earlier on PATH or selected by a relative path. Running miy may start the wrong copy.' >&2
  echo 'Use the installed path above or put its directory first. Then run command -v miy and miy --version.' >&2
fi
echo 'In a new terminal, run command -v miy. If missing or different from the installed path, add the export once at the end of your shell startup file.'
if [[ "${SHELL:-}" = */zsh && "$OSTYPE" = darwin* && -n "${ZDOTDIR:-}" &&
      "${MIY_INSTALL_ONLINE_SOURCE:-}" != "$source_binary" ]]; then
  # The macOS system zsh may skip profiles with its internal Meta byte.
  zsh_meta_byte() {
    local LC_ALL=C
    [[ "$1" = *$'\203'* ]]
  }
  if zsh_meta_byte "$ZDOTDIR"; then
    echo 'After opening a shell, compare command -v miy with the installed path. If different, repeat the printed export in that shell or use the full path.'
    echo 'macOS zsh may skip .zshrc with this ZDOTDIR. Use the printed export in each terminal.' >&2
    echo 'For new terminals, ask your administrator to normalize ZDOTDIR where it is set before zsh starts, or choose a user-owned --prefix already on PATH.' >&2
    # A profile that prepends an older version would override the temporary PATH.
    echo 'This temporary shell skips user startup files. It does not change future terminals.'
    printf 'Try a new shell once: env PATH=%s:"$PATH" /bin/zsh -fi\n' "$path_word"
    if [[ "$ZDOTDIR" = /* && -d "$ZDOTDIR" ]] && original_word=$(miy_path_word "$ZDOTDIR"); then
      if [ "$ZDOTDIR" -ef "$HOME" ]; then
        printf 'Check your startup files: env -u ZDOTDIR PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/zsh -il\n'
      elif normalized=$(printf %s "$ZDOTDIR" | /usr/bin/iconv -f UTF-8 -t UTF-8-MAC 2>/dev/null) &&
           [ "$normalized" -ef "$ZDOTDIR" ] && ! zsh_meta_byte "$normalized"; then
        printf 'Check your startup files: env ZDOTDIR="$(printf %%s %s | /usr/bin/iconv -f UTF-8 -t UTF-8-MAC)" PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/zsh -il\n' "$original_word"
      fi
    fi
  fi
fi
printf 'Check this installation now: %s/miy --version\n' "$path_word"
context_args=(--output json --no-input context init)
if [ -n "$server" ]; then context_args+=(--url "$server"); fi
if setup_result="$("$prefix/miy" "${context_args[@]}")"; then
  echo "$setup_result"
  if [[ "$setup_result" =~ \"(setupRequired|serverMismatch)\"[[:space:]]*:[[:space:]]*true ]]; then
    echo 'Use the context recovery instructions above, then run miy auth status.'
  elif status_result="$(cd "$prefix" && unset MIY_CONTEXT && ./miy --output json --no-input auth status 2>/dev/null)" && [[ "$status_result" =~ \"authenticated\"[[:space:]]*:[[:space:]]*true ]]; then
    echo 'Already signed in. For an existing app, run the global miy app setup in its project.'
  elif [[ "$status_result" =~ \"code\"[[:space:]]*:[[:space:]]*\"(login_required|session_expired_or_revoked|session_expired|unauthorized)\" ]]; then
    printf 'Next: %s/miy auth login\n' "$path_word"
  else
    echo 'Authentication status could not be verified. Inspect miy auth status before signing in.'
  fi
else
  status=$?
  # Only the typed missing-address result may defer setup. Unsupported CLIs,
  # invalid supplied URLs and damaged configurations must remain failures.
  missing_url='"code"[[:space:]]*:[[:space:]]*"server_url_required"'
  if [ -z "$server" ] && [ "$status" -eq 2 ] && [[ "$setup_result" =~ $missing_url ]]; then
    if [ "$no_input" = false ] && [ -t 0 ] && [ -t 1 ] && [ -t 2 ]; then
      if "$prefix/miy" --output text context init; then
        printf 'Server registered. Next: %s/miy auth login\n' "$path_word"
      else
        status=$?
        if [ "$status" -ne 130 ]; then
          echo 'The CLI binary is installed, but server registration failed. Run miy context init to retry.' >&2
          exit "$status"
        fi
        echo '{"installed":true,"contextInitialization":{"status":"required","setupRequired":true},"next":["miy context init","miy auth login"]}'
      fi
    else
      echo '{"installed":true,"contextInitialization":{"status":"required","setupRequired":true},"next":["miy context init","miy auth login"]}'
      echo 'No target server is configured. Run miy context init to enter its URL before login.'
    fi
  else
    echo "$setup_result"
    echo 'The CLI binary is installed, but server configuration could not be initialized. Resolve the reported error and rerun the installer or miy context init.' >&2
    exit "$status"
  fi
fi
echo "To create an app: miy app init ./my-app --id my-app --name 'My app'"

echo "To update an existing project with the same SDK bundle, run inside it: miy app setup"
echo "This updates its CLI, skills and manual. For a different SDK bundle, use miy app upgrade."
