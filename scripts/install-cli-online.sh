#!/usr/bin/env bash
# Served by Core with a configured origin and immutable, verified asset hashes.
# Keep all work inside the function: an interrupted download must not run a
# partially received installer. Requires Bash, curl, tar and SHA-256 utilities.
miy_install_online() (
  set -euo pipefail
  server=@MIY_SERVER@
  version=@MIY_VERSION@
  prefix="${MIY_INSTALL_DIR:-$HOME/.local/bin}"
  modify_path=true
  persist_path=false
  allow_downgrade=false
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --prefix) [ "$#" -ge 2 ] && [ -n "$2" ] || { echo 'Missing --prefix directory' >&2; exit 2; }; prefix="$2"; shift 2 ;;
      --no-modify-path) modify_path=false; shift ;;
      --persist-path) persist_path=true; shift ;;
      --allow-downgrade) allow_downgrade=true; shift ;;
      *) echo 'Usage: bash [--prefix DIRECTORY] [--no-modify-path | --persist-path] [--allow-downgrade]' >&2; exit 2 ;;
    esac
  done
  if [ "$modify_path" = false ] && [ "$persist_path" = true ]; then
    echo 'Choose either --no-modify-path or --persist-path.' >&2
    exit 2
  fi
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
  for tool in curl tar mktemp; do command -v "$tool" >/dev/null || { echo "Required tool: $tool" >&2; exit 1; }; done
  case "$(uname -s):$(uname -m)" in
# @MIY_ASSETS@
    *) echo 'Supported systems: Linux and macOS, x64 or ARM64.' >&2; exit 1 ;;
  esac
  if command -v sha256sum >/dev/null; then
    hash_file() { sha256sum "$1" | cut -d ' ' -f 1; }
  elif command -v shasum >/dev/null; then
    hash_file() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
  else
    echo 'Install sha256sum or shasum before running this installer.' >&2; exit 1
  fi
  temporary=$(mktemp -d "${TMPDIR:-/tmp}/miy-install.XXXXXXXX")
  trap 'rm -rf "$temporary"' EXIT
  protocols='=https'
  case "$server" in http://*) protocols='=http,https' ;; esac
  echo "Downloading miy $version for $(uname -s)/$(uname -m)..."
  curl --fail --silent --show-error --location --proto "$protocols" --proto-redir "$protocols" \
    --connect-timeout 20 --max-time 600 --retry 2 --output "$temporary/cli.tar.gz" "$url"
  [ "$(hash_file "$temporary/cli.tar.gz")" = "$sha256" ] || { echo 'CLI archive checksum mismatch; nothing installed.' >&2; exit 1; }
  entries=$(tar -tzf "$temporary/cli.tar.gz" | LC_ALL=C sort)
  [ "$entries" = $'install-cli.sh\nmiy\nrelease.json' ] || { echo 'Invalid CLI archive contents.' >&2; exit 1; }
  tar -xzf "$temporary/cli.tar.gz" -C "$temporary" miy install-cli.sh release.json
  [ -f "$temporary/miy" ] && [ ! -L "$temporary/miy" ] && [ -f "$temporary/install-cli.sh" ] && [ ! -L "$temporary/install-cli.sh" ]
  [ "$(hash_file "$temporary/miy")" = "$binary_sha256" ] || { echo 'CLI binary checksum mismatch; nothing installed.' >&2; exit 1; }
  # Published archives can contain an older file installer. Explain the
  # signing status here, before invoking the downloaded executable.
  if [[ "$OSTYPE" = darwin* ]]; then
    if ! signature=$(/usr/bin/codesign --display --verbose=4 "$temporary/miy" 2>&1); then
      echo 'Mac signature unavailable. This file may be unsigned. Ask your administrator to verify its source and notarization.'
    elif ! /usr/bin/codesign --verify --strict "$temporary/miy" >/dev/null 2>&1; then
      echo 'Mac signature verification failed. Stop and request an approved build from your administrator.' >&2
      exit 1
    elif [[ "$signature" = *"Signature=adhoc"* ]]; then
      echo 'This Mac build has an ad hoc signature, without Developer ID or notarization. If macOS blocks it, stop and request an approved build from your administrator.'
    else
      echo 'Mac signature integrity checked. This installer does not check Apple notarization. If macOS blocks it, stop and contact your administrator.'
    fi
  fi
  [ "$("$temporary/miy" --version)" = "miy $version" ] || { echo 'CLI version mismatch or incompatible system.' >&2; exit 1; }
  # The published package can predate this check. Inspect the exact target
  # only after verifying the download, before changing any files or settings.
  if [ -e "$prefix/miy" ] || [ -L "$prefix/miy" ]; then
    if [ ! -f "$prefix/miy" ] || [ -L "$prefix/miy" ] || [ ! -x "$prefix/miy" ]; then
      echo 'Existing target is not a regular executable. Inspect it and move it aside before retrying, or choose another --prefix.' >&2; exit 1
    fi
    installed=$("$prefix/miy" --version </dev/null 2>/dev/null) || installed=''
    stable='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
    if [[ "$installed" != "miy "* || ! ${installed#miy } =~ $stable || ! $version =~ $stable ]]; then
      echo 'Cannot compare CLI versions. Nothing changed. Inspect the existing file and move it aside, or choose another --prefix.' >&2; exit 1
    fi
    # Avoid a dependency on sort -V. Compare each decimal component by
    # length and then by digits, without expanding version text as arithmetic.
    IFS=. read -r -a old <<< "${installed#miy }"
    IFS=. read -r -a new <<< "$version"
    for i in 0 1 2; do
      [ "${old[i]}" = "${new[i]}" ] && continue
      if [[ ${#old[i]} -gt ${#new[i]} || ( ${#old[i]} -eq ${#new[i]} && ${old[i]} > ${new[i]} ) ]]; then
        echo "Installed $installed is newer than the server release $version." >&2
        if [ "$allow_downgrade" != true ]; then
          echo 'Nothing changed. Use a separate --prefix directory, or explicitly pass --allow-downgrade to replace it.' >&2
          exit 1
        fi
      fi
      break
    done
  fi
  MIY_INSTALL_ONLINE_SOURCE="$temporary/miy" \
    bash "$temporary/install-cli.sh" --from "$temporary/miy" --prefix "$prefix" --server "$server" --no-input
  show_persist_command=false
  if [ "$modify_path" = true ] && [ "$persist_path" = false ]; then
    # Current PATH can come from an export made in just this terminal.
    # Never source the user's profiles to guess how a future shell will start.
    hash -r
    selected="$(type -P miy || true)"
    if [[ "$selected" = /* && "$selected" -ef "$prefix/miy" ]]; then
      modify_path=false
      echo 'The installed miy is already first on PATH in this terminal. Shell startup files were left unchanged.'
      echo 'A temporary PATH may disappear. Open a new terminal and run: command -v miy'
      show_persist_command=true
    fi
  fi
  manual_path=false
  zsh_dir="${ZDOTDIR-$HOME}"
  printf -v path_line 'export PATH=%s:"$PATH"' "$path_word"
  if [ "$modify_path" = true ]; then
    # Append only to this user's shell files, preserving their existing content.
    add_miy_path() {
      local file="$1" line="$2" previous="$3" old_fish="${4:-}" found='' last
      if LC_ALL=C grep -Fqx -- "$line" "$file" 2>/dev/null; then
        found="$line"
      elif [ -n "$old_fish" ] && LC_ALL=C grep -Fqx -- "$old_fish" "$file" 2>/dev/null; then
        found="$old_fish"
      elif [ "$line" != "$previous" ] && LC_ALL=C grep -Fqx -- "$previous" "$file" 2>/dev/null; then
        # Existing user settings are never rewritten, even if an older Bash
        # wrote an entry that cannot be displayed as UTF-8.
        # Ordinary older quoting still works. Bash's dollar-quoted form
        # can contain invalid bytes and is not portable to Fish.
        if [[ "$previous" == *"\$'"* ]]; then
          printf 'Kept an older MIY entry in %s. Replace that line with:\n%s\n' "$file" "$line" >&2
          manual_path=true
          return
        fi
        found="$previous"
      fi
      if [ -n "$found" ]; then
        # Later commands can restore a previous version, including via source.
        # Compare text only. Never run a user's startup file to infer PATH.
        last=$(LC_ALL=C awk '!/^[[:space:]]*(#|$)/ { last = $0 } END { print last }' "$file")
        # Older Fish entries leave an existing directory in place. Only an
        # explicit request should add a new entry that moves it to the front.
        if [ "$last" = "$found" ] &&
           [[ "$persist_path" = false || -z "$old_fish" || "$found" = "$line" ]]; then return; fi
        if [ "$persist_path" = false ]; then
          printf 'Later startup commands in %s may select a different miy. Check command -v miy in a new terminal. To put this installation first, rerun with --persist-path and the same --prefix.\n' "$file" >&2
          manual_path=true
          show_persist_command=true
          return
        fi
      fi
      printf '\n# miy CLI\n%s\n' "$line" >> "$file"
    }
    printf -v previous_line 'export PATH=%q:"$PATH"' "$prefix"
    profiles=("$HOME/.profile")
    case "${SHELL:-/bin/bash}" in
      */zsh)
        # Do not invent a directory or write relative to the installer's cwd.
        if [[ "$zsh_dir" = /* ]] && [ -d "$zsh_dir" ] && miy_path_word "$zsh_dir" >/dev/null; then
          profiles+=("$zsh_dir/.zshrc")
        else
          echo 'Check ZDOTDIR. Add the printed PATH entry to your zsh startup file manually.' >&2
          manual_path=true
        fi ;;
      */bash) profiles+=("$HOME/.bashrc");
        if [ -f "$HOME/.bash_profile" ]; then profiles+=("$HOME/.bash_profile");
        elif [ -f "$HOME/.bash_login" ]; then profiles+=("$HOME/.bash_login"); fi ;;
      */fish)
        mkdir -p "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d"
        # Fish also treats backslashes specially inside single quotes.
        fish_backslash='\\'
        fish_quote="\\'"
        # Quote replacement values so Bash 5.2+ keeps both backslashes with patsub_replacement.
        fish_path=${prefix//\\/"$fish_backslash"}
        fish_path=${fish_path//\'/"$fish_quote"}
        # conf.d already persists this choice. Avoid universal-variable writes.
        printf -v fish_line "fish_add_path --path --move -- '%s'" "$fish_path"
        printf -v old_fish_line "fish_add_path -- '%s'" "$fish_path"
        printf -v previous_fish 'fish_add_path -- %q' "$prefix"
        fish_profile="${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/miy.fish"
        add_miy_path "$fish_profile" "$fish_line" "$previous_fish" "$old_fish_line" ;;
    esac
    for profile in "${profiles[@]}"; do
      add_miy_path "$profile" "$path_line" "$previous_line"
    done
  fi
  if [ "$show_persist_command" = true ]; then
    echo 'If miy is missing or a different copy opens, save this directory in your shell startup files with:'
    printf 'curl -fsSL %q | bash -s -- --persist-path --prefix %s\n' "$server/api/v1/cli/install.sh" "$path_word"
  fi
  # macOS zsh can skip .zshrc when an exported ZDOTDIR contains its
  # internal Meta byte. Never run a user's startup files to probe for this.
  zsh_meta_byte() {
    local LC_ALL=C
    [[ "$1" = *$'\203'* ]]
  }
  if [[ "${SHELL:-}" = */zsh && "$OSTYPE" = darwin* ]] && zsh_meta_byte "${ZDOTDIR:-}"; then
    echo 'macOS zsh may skip .zshrc with this ZDOTDIR. This installer does not change ZDOTDIR.' >&2
    echo 'For new terminals, ask your administrator to normalize ZDOTDIR where it is set before zsh starts, or choose a user-owned --prefix already on PATH.' >&2
    echo 'After opening a shell, compare command -v miy with the installed path. If different, repeat the printed export in that shell or use the full path.'
    # Even a correctly loaded profile may prepend a previous installation.
    echo 'This temporary shell skips user startup files. It does not change future terminals.'
    printf 'Try a new shell once: env PATH=%s:"$PATH" /bin/zsh -fi\n' "$path_word"
    # Check normal startup with a system PATH independent of this terminal.
    if [[ "$manual_path" = true || "$zsh_dir" != /* || ! -d "$zsh_dir" ]]; then
      echo 'Check your zsh startup file before opening a new terminal.' >&2
    elif [ "$zsh_dir" -ef "$HOME" ]; then
      printf 'Check your startup files: env -u ZDOTDIR PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/zsh -il\n'
    elif normalized=$(printf %s "$zsh_dir" | /usr/bin/iconv -f UTF-8 -t UTF-8-MAC 2>/dev/null) &&
         [ "$normalized" -ef "$zsh_dir" ] && ! zsh_meta_byte "$normalized" &&
         original_word=$(miy_path_word "$zsh_dir"); then
      # Normalize inside the new command. A clipboard or input method can
      # recompose the printed directory name and reintroduce the bad byte.
      printf 'Check your startup files: env ZDOTDIR="$(printf %%s %s | /usr/bin/iconv -f UTF-8 -t UTF-8-MAC)" PATH=/usr/bin:/bin:/usr/sbin:/sbin /bin/zsh -il\n' "$original_word"
    fi
    manual_path=true
  fi
  if [ "$manual_path" = true ]; then
    if [[ "${SHELL:-}" = */fish ]]; then
      printf 'For this Fish terminal: %s\n' "$fish_line"
    else
      printf 'For this terminal (Bash or Zsh): %s\n' "$path_line"
    fi
  elif [ "$modify_path" = true ]; then
    echo 'Open a new terminal to use the updated PATH. Compare command -v miy with the installed path and run miy --version.'
    echo 'If another copy is selected, use the full path and check the order of your shell startup commands.'
  fi
  printf 'Check this installation now: %s/miy --version\n' "$path_word"
  printf 'If sign-in is required, use: %s/miy auth login\n' "$path_word"

)
miy_install_online "$@"
