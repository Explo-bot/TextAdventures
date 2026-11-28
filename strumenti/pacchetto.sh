#!/usr/bin/env bash
# Crea i pacchetti Debian x86-64 incrementando il numero di build.
# Da eseguire su Debian 13 (anche in WSL), da qualsiasi cartella.
#
#   strumenti/pacchetto.sh                      build + 1, pacchetto pubblico
#   strumenti/pacchetto.sh --versione 0.3.0     cambia anche la versione
#   strumenti/pacchetto.sh --stessa-build       ricrea senza incrementare
#   strumenti/pacchetto.sh --privato CONFIG     anche dist/privato/ con la configurazione
#                                               indicata e avvia.sh con le chiavi (mai in git)
set -euo pipefail
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
SRC=$(cd "$(dirname "$(readlink -f "$0")")/.." && pwd)
LAVORO=${LAVORO:-$HOME/build-avventura}
versione="" incrementa=1 config_privata=""
while [ $# -gt 0 ]; do
  case $1 in
    --versione) versione=${2:?manca il numero di versione}; shift 2 ;;
    --stessa-build) incrementa=0; shift ;;
    --privato) config_privata=$(readlink -f "${2:?manca il file di configurazione}"); shift 2 ;;
    *) echo "opzione sconosciuta: $1" >&2; exit 2 ;;
  esac
done
[ -z "$config_privata" ] || [ -f "$config_privata" ] || { echo "configurazione non trovata" >&2; exit 2; }
if [ -n "$versione" ] && ! [[ $versione =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "la versione deve avere la forma X.Y.Z" >&2; exit 2
fi

# Se qualcosa fallisce, versione e build tornano come prima.
rm -rf "$LAVORO/prima" "$LAVORO/sorgenti" "$LAVORO/pacchetto"
mkdir -p "$LAVORO/prima" "$LAVORO/sorgenti" "$LAVORO/pacchetto"
cp "$SRC/motore/BUILD" "$SRC/motore/Cargo.toml" "$SRC/motore/Cargo.lock" "$LAVORO/prima/"
ripristina() {
  cp "$LAVORO/prima/BUILD" "$LAVORO/prima/Cargo.toml" "$LAVORO/prima/Cargo.lock" "$SRC/motore/"
  echo "ERRORE: pacchetto non creato, versione e build invariate" >&2
}
trap ripristina ERR

if [ -n "$versione" ]; then
  sed -i "0,/^version = \"[^\"]*\"/s//version = \"$versione\"/" "$SRC/motore/Cargo.toml"
  sed -i "/^name = \"avventura\"/{n;s/\"[^\"]*\"/\"$versione\"/}" "$SRC/motore/Cargo.lock"
fi
versione=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$SRC/motore/Cargo.toml" | head -1)
build=$(tr -dc '0-9' < "$SRC/motore/BUILD")
if [ "$incrementa" = 1 ]; then
  build=$((build + 1))
  echo "$build" > "$SRC/motore/BUILD"
fi
NOME=avventura-$versione-x86_64-debian13
echo "== Avventura $versione (build $build)"

(cd "$SRC" && tar --exclude=motore/target -cf - motore avventure config/config.esempio.toml) | tar -xf - -C "$LAVORO/sorgenti"
cd "$LAVORO/sorgenti/motore"
export CARGO_TARGET_DIR="$LAVORO/target"
cargo test --release > "$LAVORO/test.log" 2>&1 || { grep -E "FAILED|panicked|^error" "$LAVORO/test.log"; false; }
echo "test superati: $(awk '/^test result/ {s += $4} END {print s}' "$LAVORO/test.log")"
cargo build --release 2>&1 | tail -1
BIN="$CARGO_TARGET_DIR/release/avventura"
echo "glibc richiesta: $(objdump -T "$BIN" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)"
"$BIN" --version

D="$LAVORO/pacchetto/$NOME"
mkdir -p "$D/modelli"
cp "$BIN" "$D/avventura"
cp -r "$SRC/avventure" "$SRC/icone" "$D/"
cp "$SRC/dist/config.esempio.toml" "$SRC/dist/LEGGIMI.txt" "$SRC/dist/MANUALE.md" "$D/"
[ ! -f "$SRC/dist/modelli/LEGGIMI.txt" ] || cp "$SRC/dist/modelli/LEGGIMI.txt" "$D/modelli/"
for f in installa.sh gioca.sh gioca-telegram.sh; do tr -d '\r' < "$SRC/dist/$f" > "$D/$f"; done
tr -d '\r' < "$D/config.esempio.toml" > "$D/c" && mv "$D/c" "$D/config.esempio.toml"
printf '%s (build %s)\n' "$versione" "$build" > "$D/VERSIONE"
chmod -R u=rwX,go=rX "$D"
chmod 755 "$D/avventura" "$D"/*.sh
pacchetta() { tar --owner=0 --group=0 -czf "$1" -C "$LAVORO/pacchetto" "$NOME"; }
pacchetta "$SRC/dist/$NOME.tar.gz"
echo "pubblico: dist/$NOME.tar.gz"

if [ -n "$config_privata" ]; then
  mkdir -p "$D/config" "$SRC/dist/privato"
  tr -d '\r' < "$config_privata" > "$D/config/config.toml"
  {
    printf '#!/usr/bin/env bash\n# Avvio del bot (contiene le chiavi segrete: non condividerlo).\nset -euo pipefail\n'
    tr -d '\r' < "$SRC/avvia.sh" | grep -E '^export [A-Z_]+='
    printf '# export ANTHROPIC_API_KEY="..."\n# export OPENAI_API_KEY="..."\n# export OPENROUTER_API_KEY="..."\n'
    printf '\ncd "$(dirname "$(readlink -f "$0")")"\n'
    printf 'if [ "${1:-}" = "--verifica" ]; then\n  exec ./avventura telegram --verifica\nfi\n'
    printf './avventura telegram --verifica\nexec ./avventura telegram\n'
  } > "$D/avvia.sh"
  chmod 700 "$D/avvia.sh"
  chmod 600 "$D/config/config.toml"
  pacchetta "$SRC/dist/privato/$NOME.tar.gz"
  echo "privato:  dist/privato/$NOME.tar.gz"
fi
trap - ERR
rm -rf "$LAVORO/pacchetto" "$LAVORO/prima"
