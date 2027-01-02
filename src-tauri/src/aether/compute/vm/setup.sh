# Everything above was written by Aether for one PC and one project. It holds public keys and labels, no secrets.
#
# Prepares a Debian 13 or Ubuntu 24.04 machine to compile and to run agents for Aether. It can be run again at any
# time: it keeps the accounts, sessions and work that already exist and only adds what is missing.

set -Eeuo pipefail
umask 022
SELF=$(readlink -f "$0")
cd /
export LC_ALL=C.UTF-8 DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a

NODE_BIN=/usr/local/bin/aether-node
LIB=/usr/local/lib/aether-node
ETC=/etc/aether-node
CACHE=/var/cache/aether-node
MIN_BUILD_MIB=14336
MIN_BUILD_DISK_GIB=45
WORK=''

say() { printf '\n\033[1m%s\033[0m\n' "$*"; }
note() { printf '  %s\n' "$*"; }
stop() { trap - ERR; printf '\n\033[31mNo se pudo terminar: %s\033[0m\n' "$*" >&2; exit 1; }
trap 'stop "falló un paso (línea $LINENO). Vuelve a ejecutar el mismo comando: conserva lo que ya está hecho."' ERR
trap '[ -z "$WORK" ] || rm -rf -- "$WORK"' EXIT

home_of() { getent passwd "$1" | cut -d: -f6; }

# Runs a command in a folder as an account, with nothing inherited from the administrator. Whatever is inside a home
# is read and written this way: a link planted there must not lead the administrator to another file.
as() {
  local user=$1 folder=$2 home; shift 2
  home=$(home_of "$user")
  setpriv --reuid "$(id -u "$user")" --regid "$(id -g "$user")" --init-groups env -i -C "$folder" HOME="$home" USER="$user" \
    LOGNAME="$user" SHELL=/bin/bash TERM="${TERM:-dumb}" LANG=C.UTF-8 PATH="$home/.local/bin:/usr/local/bin:/usr/bin:/bin" \
    XDG_RUNTIME_DIR="/run/user/$(id -u "$user")" "$@"
}

# Runs a command with the same headless environment an isolated mission uses (no D-Bus or XDG_RUNTIME_DIR),
# so file-backed CLIs such as Antigravity store and read credentials identically to aether-node missions.
as_headless() {
  local user=$1 folder=$2 home; shift 2
  home=$(home_of "$user")
  setpriv --reuid "$(id -u "$user")" --regid "$(id -g "$user")" --init-groups env -i -C "$folder" HOME="$home" USER="$user" \
    LOGNAME="$user" SHELL=/bin/bash TERM="${TERM:-dumb}" LANG=C.UTF-8 PATH="$home/.local/bin:/usr/local/bin:/usr/bin:/bin" "$@"
}

prepare_agy_home() {
  local user=$1 home; home=$(home_of "$user")
  as "$user" "$home" bash -c '
    set -e
    for dir in .gemini .cache; do
      if [ -L "$dir" ] || { [ -e "$dir" ] && [ ! -d "$dir" ]; }; then exit 1; fi
      mkdir -p -m 700 "$dir"
      chmod 700 "$dir"
    done
  '
}

gentle_shell_model() {
  local user=$1 file configured=''
  file=$(policy_of agent "$user")
  if [ -f "$file" ]; then
    configured=$(as "$user" / /usr/bin/node -e '
      try {
        const p = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
        process.stdout.write(String(p?.agents?.["gentle-shell"]?.model ?? ""));
      } catch {}
    ' "$file" 2>/dev/null || true)
  fi
  if [ -n "$configured" ]; then printf '%s' "$configured"; else printf '%s' "${MODELS[gentle-shell]:-}"; fi
}

pi_provider_present() {
  local user=$1 provider=$2 home; home=$(home_of "$user")
  as "$user" "$home" /usr/bin/node -e '
    const fs = require("fs");
    const provider = process.argv[1];
    for (const rel of [".gentle-shell/agent/auth.json", ".pi/agent/auth.json"]) {
      try {
        const obj = JSON.parse(fs.readFileSync(rel, "utf8"));
        if (obj && typeof obj === "object" && Object.prototype.hasOwnProperty.call(obj, provider)) process.exit(0);
      } catch {}
    }
    process.exit(1);
  ' "$provider"
}

opencode_provider_listed() {
  local user=$1 bin=$2 provider=$3 out
  [ -n "$provider" ] || return 1
  out=$(as_headless "$user" / "$bin" auth list 2>/dev/null </dev/null) || return 1
  printf '%s' "$out" | PROVIDER="$provider" /usr/bin/node -e '
    const fs = require("fs");
    const target = (process.env.PROVIDER || "").toLowerCase();
    const text = fs.readFileSync(0, "utf8");
    const clean = text.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "").toLowerCase();
    const tokens = clean.split(/[^a-z0-9._-]+/).filter(Boolean);
    process.exit(target && tokens.includes(target) ? 0 : 1);
  '
}

ask() {
  local answer=''
  [ -t 0 ] || return 1
  read -r -p "  $1 [S/n] " answer
  case $answer in [nN]*) return 1 ;; *) return 0 ;; esac
}

check_machine() {
  [ "$(id -u)" = 0 ] || stop "hace falta permiso de administrador: sudo bash $SELF"
  [ "$(uname -m)" = x86_64 ] || stop 'Aether solo admite máquinas x86-64.'
  command -v apt-get >/dev/null || stop 'crea la máquina con Debian 13.'
  [ -d /run/systemd/system ] || stop 'esta máquina no arrancó con systemd.'
  local version; version=$(systemctl --version | sed -n '1s/^systemd \([0-9]*\).*/\1/p')
  [ "${version:-0}" -ge 255 ] || stop 'este Linux es demasiado antiguo para aislar los trabajos. Crea la máquina con Debian 13.'
}

packages() {
  local wanted=(git curl ca-certificates xz-utils bubblewrap socat dbus-user-session build-essential pkg-config zsh ripgrep openssh-server) missing=() name
  for name in "${wanted[@]}"; do dpkg-query -W -f='${Status}' "$name" 2>/dev/null | grep -q 'install ok' || missing+=("$name"); done
  [ ${#missing[@]} -gt 0 ] || return 0
  say 'Instalando los paquetes del sistema'
  # A new machine may still be installing its first updates.
  apt-get -o DPkg::Lock::Timeout=600 update -qq
  apt-get -o DPkg::Lock::Timeout=600 install -y -qq --no-install-recommends "${missing[@]}" >/dev/null
}

install_node() {
  local major; major=$(/usr/bin/node --version 2>/dev/null | sed -n 's/^v\([0-9]*\).*/\1/p' || true)
  [ "${major:-0}" -lt 24 ] || return 0
  say 'Instalando Node 24'
  local from=https://nodejs.org/dist/latest-v24.x file
  curl -fsSL "$from/SHASUMS256.txt" -o "$WORK/node.sums"
  file=$(awk '$2 ~ /linux-x64\.tar\.xz$/ {print $2}' "$WORK/node.sums")
  curl -fsSL "$from/$file" -o "$WORK/$file"
  (cd "$WORK" && awk -v f="$file" '$2 == f' node.sums | sha256sum --check --quiet)
  tar -xJf "$WORK/$file" -C /usr --strip-components=1 --no-same-owner --exclude='*/README.md' --exclude='*/CHANGELOG.md' --exclude='*/LICENSE'
}

install_rust() {
  [ ! -x /usr/bin/cargo ] || [ ! -x /usr/bin/rustc ] || return 0
  say 'Instalando Rust'
  local from=https://static.rust-lang.org/dist version name
  curl -fsSL "$from/channel-rust-stable.toml" -o "$WORK/rust.toml"
  version=$(sed -n '/^\[pkg\.rust\]$/,/^version/s/^version = "\([0-9.]*\).*/\1/p' "$WORK/rust.toml")
  name="rust-$version-x86_64-unknown-linux-gnu"
  curl -fsSL "$from/$name.tar.xz" -o "$WORK/$name.tar.xz"
  curl -fsSL "$from/$name.tar.xz.sha256" -o "$WORK/$name.tar.xz.sha256"
  (cd "$WORK" && sha256sum --check --quiet "$name.tar.xz.sha256")
  tar -xJf "$WORK/$name.tar.xz" -C "$WORK"
  "$WORK/$name/install.sh" --prefix=/usr --components=rustc,cargo,rust-std-x86_64-unknown-linux-gnu --disable-ldconfig >/dev/null
}

install_windows_target() {
  local from=https://static.rust-lang.org/dist version name lib
  say 'Preparando el compilador de Windows x64 para esta máquina Linux'
  apt-get -o DPkg::Lock::Timeout=600 update -qq
  apt-get -o DPkg::Lock::Timeout=600 install -y -qq --no-install-recommends \
    gcc-mingw-w64-x86-64 binutils-mingw-w64-x86-64 mingw-w64-x86-64-dev >/dev/null
  [ -x /usr/bin/x86_64-w64-mingw32-gcc ] || stop 'no se encontró el enlazador de Windows.'
  lib=$(/usr/bin/rustc --print target-libdir --target x86_64-pc-windows-gnu)
  compgen -G "$lib/libstd-*.rlib" >/dev/null && return 0
  version=$(/usr/bin/rustc --version | awk '{ print $2 }')
  [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || stop 'instala el target x86_64-pc-windows-gnu para tu versión de Rust.'
  name="rust-std-$version-x86_64-pc-windows-gnu"
  curl -fsSL "$from/$name.tar.xz" -o "$WORK/$name.tar.xz"
  curl -fsSL "$from/$name.tar.xz.sha256" -o "$WORK/$name.tar.xz.sha256"
  (cd "$WORK" && sha256sum --check --quiet "$name.tar.xz.sha256")
  tar -xJf "$WORK/$name.tar.xz" -C "$WORK"
  "$WORK/$name/install.sh" --prefix=/usr --disable-ldconfig >/dev/null
  compgen -G "$lib/libstd-*.rlib" >/dev/null || stop 'no se encontró la biblioteca de Rust para Windows.'
}

install_aether_node() {
  if [ -x "$NODE_BIN" ] && [ "$(cat "$LIB/source" 2>/dev/null)" = "$SOURCE" ]; then return 0; fi
  say 'Preparando el programa que recibe los trabajos (tarda un par de minutos)'
  mkdir -p "$WORK/node/code" "$WORK/node/build"
  unpack "$WORK/node/code"
  # Neither the administrator nor an account with a session compiles it.
  chown -R nobody "$WORK/node"
  as nobody "$WORK/node/build" env HOME="$WORK/node/build" CARGO_HOME="$WORK/node/build/cargo" CARGO_TARGET_DIR="$WORK/node/build/target" AETHER_NODE_SOURCE="$SOURCE" \
    cargo build --quiet --locked --release --manifest-path "$WORK/node/code/crates/aether-node/Cargo.toml" --bin aether-node
  chmod g-w,o-w /usr/local /usr/local/bin
  install -o root -g root -m 755 "$WORK/node/build/target/release/aether-node" "$NODE_BIN.new"
  mv -f "$NODE_BIN.new" "$NODE_BIN"
  mkdir -p "$LIB"
  printf '%s\n' "$SOURCE" > "$LIB/source"
}

administrator() {
  local uid groups sudo_out
  uid=$(id -u "$1") && groups=$(id -nG "$1") || return 0
  [ "$uid" != 0 ] || return 0
  [[ " $groups " =~ ' '(root|sudo|google-sudoers|wheel|admin|docker|lxd)' ' ]] && return 0
  if command -v sudo >/dev/null; then
    # Debian 13 (sudo 1.9.16+) exits 0 even when a user has no sudoers rules.
    # Parse English output under LC_ALL=C and fail closed on any unexpected result.
    sudo_out=$(LC_ALL=C sudo -n -l -U "$1" 2>&1) || true
    case "$sudo_out" in
      *"may run the following commands"*) return 0 ;;
      *"is not allowed to run sudo"*|*"may not run sudo"*) return 1 ;;
      *) return 0 ;;
    esac
  fi
  return 1
}

require_unprivileged() {
  if administrator "$1"; then stop "la cuenta $1 tiene privilegios de administrador o no se pudo comprobar. Usa una cuenta sin privilegios."; fi
}

create_account() {
  local user=$1 uid
  id "$user" >/dev/null 2>&1 || useradd --create-home --shell /bin/bash "$user"
  require_unprivileged "$user"
  uid=$(id -u "$user")
  chmod go-w "$(home_of "$user")"
  # The node refuses a state that others can change, and many systems create these folders open to the group.
  as "$user" "$(home_of "$user")" bash -c 'for folder in .config .local .local/state; do [ ! -d "$folder" ] || [ -L "$folder" ] || chmod go-w "$folder"; done'
  loginctl enable-linger "$user"
  systemctl start "user@$uid.service"
  # A session opened before dbus-user-session was installed does not have its socket yet.
  [ -S "/run/user/$uid/bus" ] || as "$user" / systemctl --user start dbus.socket 2>/dev/null || true
  for _ in $(seq 1 20); do [ ! -S "/run/user/$uid/bus" ] || return 0; sleep 0.5; done
  stop "no arrancó la sesión de sistema de $user."
}

policy_of() { if [ "$1" = build ]; then echo "$(home_of "$2")/.config/aether-node/policy.json"; else echo "$(home_of "$2")/.config/aether-node-agent/policy.json"; fi; }

# The path of an agent in an account, whichever way it was installed.
program() { as "$1" / bash -lc "command -v $2" 2>/dev/null </dev/null | grep '^/' | tail -1 || true; }

signed_in() {
  local user=$1 agent=$2 bin=$3 model provider agy_bin
  case $agent in
    codex) as "$user" / "$bin" login status ;;
    claude) as "$user" / "$bin" auth status ;;
    agy)
      prepare_agy_home "$user" || return 1
      as_headless "$user" / "$bin" login --status
      ;;
    gentle-shell)
      model=$(gentle_shell_model "$user")
      case $model in
        antigravity/*|antigravity-bridge/*)
          agy_bin=$(program "$user" agy)
          [ -n "$agy_bin" ] || return 1
          prepare_agy_home "$user" || return 1
          as_headless "$user" / "$agy_bin" login --status
          ;;
        claude-bridge/*|'')
          as "$user" / bash -lc 'claude auth status'
          ;;
        */*)
          provider=${model%%/*}
          pi_provider_present "$user" "$provider"
          ;;
        *)
          as "$user" / bash -lc 'claude auth status'
          ;;
      esac
      ;;
    opencode)
      provider=${4:-}
      [ -n "$provider" ] || return 1
      opencode_provider_listed "$user" "$bin" "$provider"
      ;;
  esac >/dev/null 2>&1 </dev/null
}

install_agent() {
  local user=$1 home; home=$(home_of "$1")
  case $2 in
    codex) as "$user" "$home" npm install --silent --global --prefix "$home/.local" @openai/codex ;;
    claude) as "$user" "$home" bash -c 'curl -fsSL https://claude.ai/install.sh | bash' ;;
    agy)
      prepare_agy_home "$user" || true
      as "$user" "$home" bash -c 'curl -fsSL https://antigravity.google/cli/install.sh | bash'
      ;;
    gentle-shell) as "$user" "$home" npm install --silent --global --prefix "$home/.local" @earendil-works/pi-coding-agent gentle-pi ;;
  esac >/dev/null
}

sign_in() {
  local user=$1 agent=$2 bin=$3 model provider agy_bin pi_bin
  case $agent in
    codex) as "$user" / "$bin" login --device-auth ;;
    claude) as "$user" / "$bin" auth login ;;
    agy)
      prepare_agy_home "$user" || return 1
      as_headless "$user" / "$bin" login --no-browser
      ;;
    gentle-shell)
      model=$(gentle_shell_model "$user")
      case $model in
        antigravity/*|antigravity-bridge/*)
          agy_bin=$(program "$user" agy)
          [ -n "$agy_bin" ] || { note 'Antigravity no está instalado en esta cuenta.'; return 1; }
          prepare_agy_home "$user" || return 1
          as_headless "$user" / "$agy_bin" login --no-browser
          ;;
        claude-bridge/*|'')
          as "$user" / bash -lc 'claude auth login'
          ;;
        */*)
          provider=${model%%/*}
          pi_bin=$(program "$user" pi)
          [ -n "$pi_bin" ] || { note "No se encontró el comando pi para iniciar sesión en $provider."; return 1; }
          as_headless "$user" / "$pi_bin" auth login "$provider" --no-browser
          ;;
        *)
          as "$user" / bash -lc 'claude auth login'
          ;;
      esac
      ;;
    opencode)
      provider=${4:-}
      [ -n "$provider" ] || return 1
      as_headless "$user" / "$bin" auth login "$provider"
      ;;
  esac
}

name_of() { case $1 in codex) echo Codex ;; claude) echo Claude ;; agy) echo Antigravity ;; gentle-shell) echo 'Gentle Shell' ;; esac; }

# Every account without administrator rights where someone already uses an agent, or one new account.
AGENT_USERS=()
AGENT_SLOT_INDEX=()
OPENCODE_MODEL=''
OPENCODE_USER=''

account_matches_agent_key() {
  local user=$1 tag=$2 home; home=$(home_of "$user")
  [ -n "$home" ] || return 1
  as "$user" "$home" bash -c '
    [ -f .ssh/authorized_keys ] && [ ! -L .ssh/authorized_keys ] &&
      grep -Fq -- "$1" .ssh/authorized_keys
  ' _ "command=\"$NODE_BIN gate --client $tag --role agent\"" 2>/dev/null
}

choose_agent_accounts() {
  local home user candidates=() slot_user=() unassigned=() k tag key
  for home in /home/*; do
    user=${home##*/}
    id "$user" >/dev/null 2>&1 && [ "$(home_of "$user")" = "$home" ] || continue
    [ "$user" != "$BUILD_USER" ] && [ ! -e "$(policy_of build "$user")" ] || continue
    [ "$user" = "$AGENT_USER" ] || [ -e "$home/.config/aether-node-agent" ] || [ -d "$home/.codex" ] || [ -d "$home/.claude" ] || [ -d "$home/.gemini" ] || [ -d "$home/.gentle-shell" ] || [ -d "$home/.config/opencode" ] || continue
    if administrator "$user"; then note "La cuenta $user administra la máquina: ningún agente trabajará con ella."; continue; fi
    candidates+=("$user")
  done
  [ ${#candidates[@]} -gt 0 ] || candidates=("$AGENT_USER")
  # Preserve existing key-slot assignments for accounts already holding one of AGENT_KEYS.
  for user in "${candidates[@]}"; do
    local matched=false
    for k in "${!AGENT_KEYS[@]}"; do
      [ -z "${slot_user[$k]:-}" ] || continue
      read -r tag key <<<"${AGENT_KEYS[$k]}"
      if account_matches_agent_key "$user" "$tag"; then
        slot_user[$k]=$user
        matched=true
        break
      fi
    done
    $matched || unassigned+=("$user")
  done
  if [ ${#unassigned[@]} -gt 0 ]; then
    for user in "${unassigned[@]}"; do
      for k in "${!AGENT_KEYS[@]}"; do
        if [ -z "${slot_user[$k]:-}" ]; then
          slot_user[$k]=$user
          break
        fi
      done
    done
  fi
  AGENT_USERS=()
  AGENT_SLOT_INDEX=()
  for k in "${!AGENT_KEYS[@]}"; do
    if [ -n "${slot_user[$k]:-}" ]; then
      AGENT_USERS+=("${slot_user[$k]}")
      AGENT_SLOT_INDEX+=("$k")
    fi
  done
  if [ ${#candidates[@]} -gt ${#AGENT_KEYS[@]} ]; then
    note "Solo se usan ${#AGENT_KEYS[@]} cuentas de agentes: ${AGENT_USERS[*]}"
  fi
}

# Installs what the person wants and is in no account yet, and signs in where a session is missing.
agents() {
  local agent user path name claude_user='' model='' provider=''
  say 'Agentes'
  for agent in codex claude agy gentle-shell; do
    path=''; name=$(name_of "$agent")
    for user in "${AGENT_USERS[@]}"; do path=$(program "$user" "$agent"); [ -z "$path" ] || break; done
    if [ -z "$path" ]; then
      user=${AGENT_USERS[0]}
      if [ "$agent" = gentle-shell ]; then
        [ -n "$claude_user" ] || { note 'Gentle Shell usa la sesión de Claude: inicia primero la de Claude para añadirlo.'; continue; }
        user=$claude_user
      fi
      ask "¿Quieres usar $name en esta máquina?" || continue
      note "Instalando $name…"
      install_agent "$user" "$agent" || true
      path=$(program "$user" "$agent")
      [ -n "$path" ] || { note "No se pudo instalar $name. Lo demás sigue."; continue; }
    fi
    if ! signed_in "$user" "$agent" "$path" && ask "$name no tiene sesión en la cuenta $user. ¿Iniciarla ahora?"; then
      sign_in "$user" "$agent" "$path" || true
    fi
    if signed_in "$user" "$agent" "$path"; then
      note "$name: listo en la cuenta $user"
      [ "$agent" != claude ] || claude_user=$user
    else note "$name: instalado, pero sin sesión en la cuenta $user"; fi
  done
  # OpenCode is used only when the operator already installed and configured
  # it. Its provider/model is account-specific and must never be guessed.
  for user in "${AGENT_USERS[@]}"; do
    path=$(program "$user" opencode)
    [ -n "$path" ] || continue
    ask "¿Quieres comprobar o usar OpenCode en la cuenta $user?" || continue
    model=''
    [ -t 0 ] || continue
    read -r -p '  Modelo explícito de OpenCode (proveedor/modelo; vacío para omitir): ' model
    [[ "$model" =~ ^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$ ]] || { note 'Sin modelo provider/model: OpenCode no se añade.'; continue; }
    provider=${model%%/*}
    if ! signed_in "$user" opencode "$path" "$provider" && ask "OpenCode no muestra sesión para $provider en la cuenta $user. ¿Iniciarla ahora?"; then
      sign_in "$user" opencode "$path" "$provider" || true
    fi
    if signed_in "$user" opencode "$path" "$provider"; then
      OPENCODE_MODEL=$model
      OPENCODE_USER=$user
      note "OpenCode: listo en la cuenta $user con el modelo indicado"
      break
    else
      note "OpenCode: instalado, pero sin sesión verificada para $provider en la cuenta $user"
    fi
  done
}

mirror_of() { echo "$(home_of "$1")/aether/${2:0:12}.git"; }

# A complete local copy of the project. The node never contacts a remote by itself.
mirror() {
  local user=$1 url=$3 home path; home=$(home_of "$user"); path=$(mirror_of "$user" "$2")
  as "$user" "$home" mkdir -p aether
  if ! as "$user" "$home" test -d "$path"; then
    as "$user" "$home" rm -rf -- "$path.new"
    if [ -z "$url" ] || ! as "$user" "$home" env GIT_TERMINAL_PROMPT=0 git clone --quiet --bare --no-local "$url" "$path.new"; then
      note 'El proyecto no se puede descargar sin contraseña: Aether enviará el código desde tu PC.'
      as "$user" "$home" rm -rf -- "$path.new"
      as "$user" "$home" git init --quiet --bare "$path.new"
    fi
    as "$user" "$home" mv -- "$path.new" "$path"
  elif [ -n "$url" ] && as "$user" "$path" git config --get remote.origin.url >/dev/null; then
    as "$user" "$path" env GIT_TERMINAL_PROMPT=0 git fetch --quiet origin '+refs/heads/*:refs/heads/*' || note 'No se pudo actualizar la copia del proyecto; se usa la que ya estaba.'
  fi
  # The agent role refuses files over 64 MiB.
  as "$user" "$path" git -c pack.packSizeLimit=48m -c repack.writeBitmaps=false repack -a -d -q
}

can_build() {
  [ "$(awk '/^MemTotal:/ {print int($2/1024)}' /proc/meminfo)" -ge "$MIN_BUILD_MIB" ] || { note 'Con menos de 16 GB de memoria esta máquina solo ejecuta agentes; no compila.'; return 1; }
  [ -e "$CACHE/$PROJECT" ] || [ "$(df --output=avail -BG /home | tail -1 | tr -dc 0-9)" -ge "$MIN_BUILD_DISK_GIB" ] || { note "Para compilar hacen falta $MIN_BUILD_DISK_GIB GB libres: esta máquina solo ejecutará agentes."; return 1; }
}

# Whether the project brings the script the node compiles with.
has_recipe() { as "$1" "$(mirror_of "$1" "$2")" git cat-file -e HEAD:scripts/verify.mjs 2>/dev/null; }

tool_versions() { local name; for name in git node npm cargo rustc; do printf '%s\t%s\n' "$name" "$("/usr/bin/$name" --version | head -n 1)"; done; }

# The dependencies of the latest version of the project. Compiling has no network.
cache() {
  local user=$1 project=$2 path folder target="$CACHE/$2" locks lock name; path=$(mirror_of "$user" "$project"); folder="$WORK/$project"
  locks=$({ as "$user" "$path" git ls-tree -r HEAD | awk -F'\t' '$2 ~ /(^|\/)(Cargo\.lock|package-lock\.json)$/'; tool_versions; } | sha256sum | cut -d' ' -f1)
  [ "$(cat "$target/locks.sha256" 2>/dev/null)" != "$locks" ] || return 0
  say 'Descargando las dependencias para compilar sin red'
  mkdir -p "$folder"; chown "$user:" "$folder"
  as "$user" "$folder" git clone --quiet "$path" code
  while IFS= read -r lock <&3; do
    as "$user" "$folder/code" env CARGO_HOME="$folder/cargo" cargo fetch --quiet --locked --manifest-path "${lock%.lock}.toml"
  done 3< <(as "$user" "$folder/code" git ls-files | grep -E '(^|/)Cargo\.lock$')
  if [ -f "$folder/code/package-lock.json" ]; then
    as "$user" "$folder/code" npm ci --silent --ignore-scripts --no-audit --no-fund --cache "$folder/npm"
  fi
  # A build that is running keeps using the folder it started with, so the one before stays until the next change.
  rm -rf -- "$target.new" "$target.old"
  mkdir -p "$target.new/cargo/registry" "$target.new/cargo/git" "$target.new/npm"
  for name in cargo/registry cargo/git npm; do
    [ ! -d "$folder/$name" ] || cp -r "$folder/$name/." "$target.new/$name/"
  done
  rm -rf -- "$target.new/npm/_logs"
  tool_versions | /usr/bin/node -e 'const rows=require("fs").readFileSync(0,"utf8").trim().split("\n").map(r=>r.split("\t"));process.stdout.write(JSON.stringify(Object.fromEntries(rows)))' > "$target.new/toolchain.json"
  printf '%s\n' "$locks" > "$target.new/locks.sha256"
  chown -Rh root:root "$target.new"
  chmod -R u=rwX,go=rX "$target.new"
  [ ! -d "$target" ] || mv "$target" "$target.old"
  mv "$target.new" "$target"
}

# Adds this project, and the agents found, to the policy of an account. Prints the name Aether knows the account by.
policy() {
  local role=$1 user=$2 id=$3; shift 3
  as "$user" / /usr/bin/node - "$role" "$(policy_of "$role" "$user")" "$id" "$PROJECT" "$(mirror_of "$user" "$PROJECT")" "$@" <<'NODE'
const [role, file, id, project, sourceBare, ...found] = process.argv.slice(2);
const fs = require('fs'), path = require('path');
const folder = path.dirname(file);
fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
fs.chmodSync(folder, 0o700);
fs.chmodSync(path.dirname(folder), 0o700);
const saved = fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : { version: 1, machine: id };
saved.projects ??= {};
const before = saved.projects[project] ?? {};
saved.projects[project] = { ...before, sourceBare: before.sourceBare ?? sourceBare, allowImport: true };
if (role === 'build') {
  Object.assign(saved.projects[project], { full: true, release: true });
  if (found[0] === 'release-windows') saved.projects[project].releaseWindows = true;
} else {
  saved.network = true;
  saved.spending = false;
  saved.terminal = true;
  saved.agents ??= {};
  // The first format fixed one version of Codex; now each start names the installed one.
  if (saved.codexPath) saved.agents.codex = { path: saved.codexPath, model: saved.model, sessionAlias: saved.sessionAlias, ...(saved.codexHome ? { home: saved.codexHome } : {}) };
  for (const field of ['codexPath', 'codexVersion', 'codexHome', 'model', 'sessionAlias']) delete saved[field];
  for (const entry of found) {
    const [agent, program, model] = entry.split('\t');
    saved.agents[agent] = { model, sessionAlias: 'vm', ...saved.agents[agent], path: program };
    if (agent === 'opencode') saved.agents[agent].model = model;
  }
}
fs.writeFileSync(`${file}.new`, JSON.stringify(saved, null, 2) + '\n', { mode: 0o600 });
fs.renameSync(`${file}.new`, file);
console.log(saved.machine);
NODE
}

# PTY allocation does not remove the forced command or enable any forwarding.
allow_key() {
  local role=$1 user=$2 tag=$3 key=$4 options=restrict
  if [ "$role" = agent ]; then options=restrict,pty; fi
  as "$user" "$(home_of "$user")" /usr/bin/node - "$tag" "$options,command=\"$NODE_BIN gate --client $tag --role $role\" $key" <<'NODE'
const fs = require('fs');
const [tag, replacement] = process.argv.slice(2);
const file = '.ssh/authorized_keys';
fs.mkdirSync('.ssh', { recursive: true, mode: 0o700 });
if (!fs.lstatSync('.ssh').isDirectory()) throw Error('unsafe key directory');
fs.chmodSync('.ssh', 0o700);
const stat = fs.lstatSync(file, { throwIfNoEntry: false });
if (stat && !stat.isFile()) throw Error('unsafe key file');
const prior = stat ? fs.readFileSync(file, 'utf8').split('\n') : [];
// Replace every old managed entry for this controller without changing unrelated keys.
const kept = prior.filter(line => !line.startsWith('restrict,') ||
  !line.includes('command="/usr/local/bin/aether-node gate --client ' + tag + ' --role '));
if (kept.at(-1) === '') kept.pop();
const temp = file + '.' + process.pid;
fs.writeFileSync(temp, [...kept, replacement, ''].join('\n'), { flag: 'wx', mode: 0o600 });
fs.renameSync(temp, file);
NODE
}

ssh_port() { local port; port=$(/usr/sbin/sshd -T 2>/dev/null | awk '$1 == "port" && !seen++ {print $2}' || true); echo "${port:-22}"; }

metadata() { curl -fs -m 3 -H 'Metadata-Flavor: Google' "http://metadata.google.internal/computeMetadata/v1/$1" 2>/dev/null || true; }

# A machine that is paid by the hour stops by itself, even if the PC is off or offline.
stop_timer() {
  local seconds=$((STOP_HOURS * 3600)) up; up=$(cut -d. -f1 /proc/uptime)
  cat > /etc/systemd/system/aether-stop.service <<'UNIT'
[Unit]
Description=Aether: stop this machine

[Service]
Type=oneshot
ExecStart=/usr/bin/systemctl poweroff
UNIT
  cat > /etc/systemd/system/aether-stop.timer <<UNIT
[Unit]
Description=Aether: stop this machine $STOP_HOURS hours after it starts

[Timer]
OnBootSec=${seconds}s
AccuracySec=1min

[Install]
WantedBy=timers.target
UNIT
  mkdir -p "$ETC"
  printf '%s\n' "$seconds" > "$ETC/stop-after-seconds"
  systemctl daemon-reload
  systemctl enable --quiet aether-stop.timer
  # Starting a timer whose time already passed would stop the machine right now.
  if [ $((seconds - up)) -gt 900 ]; then systemctl restart aether-stop.timer
  else note "Lleva más de $STOP_HOURS horas encendida. Detenla e iníciala para que vuelva a contar el plazo."; fi
}

# Refreshes the copies and the dependencies each time the machine starts.
refresh_service() {
  mkdir -p "$LIB" "$ETC"
  touch "$ETC/projects"
  { grep -v "^$PROJECT " "$ETC/projects" || true; printf '%s %s\n' "$PROJECT" "$PROJECT_URL"; } > "$WORK/projects"
  install -m 644 "$WORK/projects" "$ETC/projects"
  [ "$SELF" = "$LIB/setup.sh" ] || install -m 755 "$SELF" "$LIB/setup.sh"
  cat > /etc/systemd/system/aether-refresh.service <<UNIT
[Unit]
Description=Aether: update the copies of the projects and their dependencies
Wants=network-online.target
After=network-online.target

[Service]
Type=oneshot
ExecStart=/bin/bash $LIB/setup.sh --refresh

[Install]
WantedBy=multi-user.target
UNIT
  systemctl daemon-reload
  systemctl enable --quiet aether-refresh.service
}

refresh() {
  local project url home user
  while read -r project url <&3; do
    for home in /home/*; do
      user=${home##*/}
      id "$user" >/dev/null 2>&1 && [ "$(home_of "$user")" = "$home" ] && [ -d "$(mirror_of "$user" "$project")" ] || continue
      if administrator "$user"; then continue; fi
      mirror "$user" "$project" "$url"
      if [ -e "$(policy_of build "$user")" ] && has_recipe "$user" "$project"; then cache "$user" "$project"; fi
    done
  done 3< "$ETC/projects"
}

# Asks the node itself, as the account, exactly what Aether will ask later.
verify() {
  local role=$1 user=$2 command=serve op reply=''
  [ "$role" = build ] || command=agent-serve
  for op in hello probe; do reply=$(printf '{"op":"%s","v":1,"rid":1}\n' "$op" | as "$user" / "$NODE_BIN" "$command" || true); done
  /usr/bin/node - "$role" "$user" "$reply" <<'NODE'
const [role, user, reply] = process.argv.slice(2);
let answer = {}; try { answer = JSON.parse(reply); } catch {}
const facts = answer.result;
const names = { codex: 'Codex', claude: 'Claude', agy: 'Antigravity', opencode: 'OpenCode', 'gentle-shell': 'Gentle Shell' };
let problem = '';
if (!answer.ok) problem = `el programa de Aether no respondió bien (${answer.error?.reason ?? 'sin respuesta'})`;
else if (!facts.systemd_persistent) problem = 'el sistema no pudo aislar un trabajo de prueba';
console.log(`  ${user}: ${problem || (role === 'build' ? 'lista para compilar' : 'agentes listos: ' + facts.tools.filter(t => names[t]).map(t => names[t]).join(', '))}`);
process.exitCode = problem ? 1 : 0;
NODE
}

main() {
  local auto_windows=false arg
  for arg in "$@"; do
    case "$arg" in
      --refresh)
        WORK=$(mktemp -d /var/tmp/aether-setup.XXXXXX); chmod 755 "$WORK"
        refresh
        return 0
        ;;
      --windows) auto_windows=true ;;
    esac
  done
  check_machine
  # Check both reserved names before system changes, even if discovery would skip the account.
  local reserved
  for reserved in "$AGENT_USER" "$BUILD_USER"; do
    if id "$reserved" >/dev/null 2>&1; then require_unprivileged "$reserved"; fi
  done
  # A program of an account shares this terminal while it runs: it must not be able to type in it.
  sysctl -qw dev.tty.legacy_tiocsti=0 2>/dev/null || true
  WORK=$(mktemp -d /var/tmp/aether-setup.XXXXXX); chmod 755 "$WORK"
  packages
  install_node
  install_rust
  install_aether_node
  choose_agent_accounts

  local user agent path found ready=() i slot_num tag key machine id google=false host builds=false
  for user in "${AGENT_USERS[@]}"; do create_account "$user"; done
  agents
  for i in "${!AGENT_USERS[@]}"; do
    user=${AGENT_USERS[$i]}
    slot_num=$((AGENT_SLOT_INDEX[i] + 1))
    read -r tag key <<<"${AGENT_KEYS[${AGENT_SLOT_INDEX[$i]}]}"
    found=()
    for agent in codex claude agy gentle-shell opencode; do
      path=$(program "$user" "$agent")
      if [ "$agent" = opencode ]; then
        [ -n "$path" ] && [ -n "$OPENCODE_MODEL" ] && [ "$user" = "$OPENCODE_USER" ] && found+=("$agent"$'\t'"$path"$'\t'"$OPENCODE_MODEL")
      else
        [ -z "$path" ] || ! signed_in "$user" "$agent" "$path" || found+=("$agent"$'\t'"$path"$'\t'"${MODELS[$agent]}")
      fi
    done
    if [ ${#found[@]} = 0 ] && [ ! -e "$(policy_of agent "$user")" ]; then note "La cuenta $user no tiene ningún agente con sesión; Aether no la usará."; continue; fi
    say "Preparando la cuenta $user"
    mirror "$user" "$PROJECT" "$PROJECT_URL"
    id=$SET; [ "$slot_num" = 1 ] || id="$SET-$slot_num"
    machine=$(policy agent "$user" "$id" "${found[@]}")
    allow_key agent "$user" "$tag" "$key"
    ready+=("agent $user agent-$slot_num ${tag:0:12} $machine")
  done

  if can_build; then
    say "Preparando la cuenta $BUILD_USER"
    create_account "$BUILD_USER"
    mirror "$BUILD_USER" "$PROJECT" "$PROJECT_URL"
    if has_recipe "$BUILD_USER" "$PROJECT"; then
      local windows='' answer=''
      if $auto_windows; then
        install_windows_target; windows=release-windows
      else
        if [ -t 0 ] && read -r -p '  ¿Preparar también ejecutables de Windows x64 (instala MinGW y el target de Rust)? [s/N] ' answer; then
          case $answer in
            [sS]|[sS][iIíÍ]) install_windows_target; windows=release-windows ;;
          esac
        fi
      fi
      cache "$BUILD_USER" "$PROJECT"
      read -r tag key <<<"$BUILD_KEY"
      machine=$(policy build "$BUILD_USER" "$SET-compila" "$windows")
      allow_key build "$BUILD_USER" "$tag" "$key"
      ready+=("build $BUILD_USER build ${tag:0:12} $machine")
      builds=true
    else note 'Este proyecto no trae la receta de compilación de Aether (scripts/verify.mjs): solo se usará para agentes.'; fi
  fi
  [ ${#ready[@]} -gt 0 ] || stop 'ningún agente tiene sesión y la máquina no puede compilar. Inicia sesión en uno y repite el comando.'

  host=$(metadata instance/network-interfaces/0/access-configs/0/external-ip)
  [ -z "$(metadata instance/id)" ] || google=true
  [ -n "$host" ] || host=$(hostname -I | awk '{print $1}')
  if $google; then stop_timer; fi
  refresh_service

  say 'Comprobación'
  local entry role list=()
  for entry in "${ready[@]}"; do
    read -r role user _ <<<"$entry"
    if verify "$role" "$user"; then list+=("$entry"); fi
  done
  [ ${#list[@]} -gt 0 ] || stop 'ninguna cuenta pasó la comprobación.'
  $builds || note 'Compilar no está disponible en esta máquina.'
  if $google; then note "La máquina se apagará sola $STOP_HOURS horas después de cada encendido. El disco y la IP reservada se siguen pagando mientras existan."; fi
  say 'Listo. Copia entera la línea siguiente y pégala en el chat de Aether:'
  printf '\n'
  printf '%s\n' "${list[@]}" | /usr/bin/node -e '
const [set, host, port, google, project, pin] = process.argv.slice(1);
const accounts = require("fs").readFileSync(0, "utf8").trim().split("\n").map(l => { const [, user, slot, tag, machine] = l.split(" "); return [slot, user, tag, machine]; });
const text = Buffer.from(JSON.stringify({ v: 1, set, host, port: Number(port), google: google === "true", project, pin, accounts })).toString("base64url");
const sum = require("crypto").createHash("sha256").update(text).digest("hex").slice(0, 8);
console.log(`aether-vm1:${text}.${sum}:fin`);' "$SET" "$host" "$(ssh_port)" "$google" "$PROJECT" "$(cut -d' ' -f2 /etc/ssh/ssh_host_ed25519_key.pub)"
  printf '\n'
}

main "$@"
exit 0
