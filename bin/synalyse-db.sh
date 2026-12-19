# Fonctions communes à bin/backup et bin/restore (sh POSIX, à charger par « . ») : connexion à la
# base lue comme le serveur la lit, sans jamais mettre le mot de passe sur une ligne de commande.
#
# - SYNALYSE_DATABASE_OWNER_URL, sinon SYNALYSE_DATABASE_URL ; pour chacune, NOM_FILE nomme un
#   fichier qui en tient lieu (sans son saut de ligne final). NOM et NOM_FILE donnés ensemble : erreur.
#   Une variable vide ne compte pas ; un fichier vide est une erreur.
# - SYNALYSE_DATABASE_CA_FILE : certificat de l'autorité, pour sslmode=verify-full ou verify-ca
#   (PGSSLROOTCERT), si l'adresse ne nomme pas le sien.
# - Le mot de passe est retiré de l'adresse et passe à pg_dump, pg_restore et psql par un fichier
#   de mots de passe temporaire (PGPASSFILE, mode 600), effacé à la sortie.

NL='
'
CR=$(printf '\r')

die() {
  printf '%s : %s\n' "${0##*/}" "$*" >&2
  exit 1
}

warn() {
  printf '%s : avertissement — %s\n' "${0##*/}" "$*" >&2
}

# secret NOM : valeur de NOM, ou contenu du fichier nommé par NOM_FILE ; rien si aucun n'est donné.
# Les messages nomment la variable et le fichier, jamais leur contenu.
secret() {
  eval "secret_value=\${$1:-}; secret_file=\${$1_FILE:-}"
  if [ -n "$secret_value" ] && [ -n "$secret_file" ]; then
    die "$1 et $1_FILE sont donnés tous les deux : gardez-en un seul"
  fi
  if [ -n "$secret_file" ]; then
    [ -r "$secret_file" ] && [ -f "$secret_file" ] || die "$1_FILE : lecture de $secret_file impossible"
    # « x » final : la substitution de commande garderait sinon tous les sauts de ligne finaux.
    secret_value=$(cat -- "$secret_file" && printf x) || die "$1_FILE : lecture de $secret_file impossible"
    secret_value=${secret_value%x}
    secret_value=${secret_value%"$NL"}
    secret_value=${secret_value%"$CR"}
    [ -n "$secret_value" ] || die "$1_FILE : le fichier $secret_file est vide"
  fi
  printf '%s' "$secret_value"
}

# Adresse de la base : celle du propriétaire du schéma, sinon celle de l'application.
database_url() {
  url=$(secret SYNALYSE_DATABASE_OWNER_URL) || exit 1
  if [ -z "$url" ]; then
    url=$(secret SYNALYSE_DATABASE_URL) || exit 1
  fi
  [ -n "$url" ] || die "SYNALYSE_DATABASE_OWNER_URL ou SYNALYSE_DATABASE_URL (ou leur variante _FILE) est obligatoire"
  printf '%s' "$url"
}

# Lit une adresse (URI postgres:// ou postgresql://, ou chaîne « clé=valeur ») sur l'entrée
# standard. Mode « conninfo » : l'adresse sans son mot de passe ; mode « password » : le mot de
# passe en clair (décodé de %XX pour une URI, débarrassé de ses guillemets pour « clé=valeur »).
# Exécuté par awk sous LC_ALL=C : un octet reste un octet.
split_url() {
  LC_ALL=C awk -v mode="$1" '
    function hexval(c) { return index("0123456789abcdef", tolower(c)) - 1 }
    function decode(s,   out, i, c, h, l) {
      out = ""
      for (i = 1; i <= length(s); i++) {
        c = substr(s, i, 1)
        if (c == "%" && i + 2 <= length(s)) {
          h = hexval(substr(s, i + 1, 1)); l = hexval(substr(s, i + 2, 1))
          if (h >= 0 && l >= 0) { out = out sprintf("%c", h * 16 + l); i += 2; continue }
        }
        out = out c
      }
      return out
    }
    { text = (NR == 1) ? $0 : text "\n" $0 }
    END {
      if (text ~ /^postgres(ql)?:\/\//) {
        scheme = substr(text, 1, index(text, "://") + 2)
        rest = substr(text, length(scheme) + 1)
        # Comme libpq : les identifiants précèdent le premier « @ », s’il vient avant tout « / ».
        # Un « ? » ou un « @ » de plus dans le mot de passe ne déplace donc pas la coupure.
        at = 0
        for (i = 1; i <= length(rest); i++) {
          c = substr(rest, i, 1)
          if (c == "/") break
          if (c == "@") { at = i; break }
        }
        password = ""; user = ""
        if (at) {
          userinfo = substr(rest, 1, at - 1); rest = substr(rest, at + 1)
          colon = index(userinfo, ":")
          if (colon) { user = substr(userinfo, 1, colon - 1); password = decode(substr(userinfo, colon + 1)) }
          else user = userinfo
        }
        # Paramètres : « password=… » sort de l’adresse (le dernier l’emporte, comme pour libpq).
        q = index(rest, "?")
        if (q) {
          query = substr(rest, q + 1); rest = substr(rest, 1, q - 1); kept = ""
          count = split(query, params, "&")
          for (j = 1; j <= count; j++) {
            if (params[j] == "") continue
            eq = index(params[j], "=")
            key = decode(eq ? substr(params[j], 1, eq - 1) : params[j])
            if (key == "password") { password = eq ? decode(substr(params[j], eq + 1)) : ""; continue }
            kept = kept (kept == "" ? "" : "&") params[j]
          }
          if (kept != "") rest = rest "?" kept
        }
        if (mode == "password") { printf "%s", password; exit }
        printf "%s%s%s", scheme, (at ? user "@" : ""), rest
        exit
      }
      # Chaîne « clé=valeur » : on recopie tout sauf le couple password.
      out = ""; i = 1; n = length(text); password = ""
      while (i <= n) {
        while (i <= n && substr(text, i, 1) ~ /[ \t\n]/) i++
        if (i > n) break
        start = i
        while (i <= n && substr(text, i, 1) !~ /[= \t\n]/) i++
        key = substr(text, start, i - start)
        while (i <= n && substr(text, i, 1) ~ /[ \t\n]/) i++
        if (substr(text, i, 1) != "=") { printf "%s", "adresse illisible" > "/dev/stderr"; exit 2 }
        i++
        while (i <= n && substr(text, i, 1) ~ /[ \t\n]/) i++
        raw = ""; value = ""
        if (substr(text, i, 1) == "\047") {
          raw = "\047"; i++
          while (i <= n && substr(text, i, 1) != "\047") {
            c = substr(text, i, 1)
            if (c == "\\" && i < n) { raw = raw c substr(text, i + 1, 1); value = value substr(text, i + 1, 1); i += 2; continue }
            raw = raw c; value = value c; i++
          }
          if (i > n) { printf "%s", "guillemet non fermé" > "/dev/stderr"; exit 2 }
          raw = raw "\047"; i++
        } else {
          while (i <= n && substr(text, i, 1) !~ /[ \t\n]/) {
            c = substr(text, i, 1)
            if (c == "\\" && i < n) { raw = raw c substr(text, i + 1, 1); value = value substr(text, i + 1, 1); i += 2; continue }
            raw = raw c; value = value c; i++
          }
        }
        if (key == "password") { password = value; continue }
        out = out (out == "" ? "" : " ") key "=" raw
      }
      if (mode == "password") printf "%s", password
      else printf "%s", out
    }'
}

# Prépare la connexion : CONNINFO (sans mot de passe), PGPASSFILE et PGSSLROOTCERT au besoin.
# Le fichier de mots de passe est effacé par cleanup (à appeler depuis le piège EXIT).
PASSDIR=
connect_setup() {
  url=$(database_url) || exit 1
  CONNINFO=$(printf '%s' "$url" | split_url conninfo) || die "adresse de la base illisible"
  password=$(printf '%s' "$url" | split_url password && printf x) || die "adresse de la base illisible"
  password=${password%x}
  unset url
  # Garde-fou : relue, l'adresse sans mot de passe ne doit plus en donner aucun. Sinon le mot de
  # passe passerait sur la ligne de commande de pg_dump, visible de tout compte local par ps.
  [ -z "$(printf '%s' "$CONNINFO" | split_url password)" ] \
    || die "l'adresse de la base garde un mot de passe après lecture : forme d'adresse non prise en charge"
  if [ -n "$password" ]; then
    PASSDIR=$(mktemp -d) || die "dossier temporaire impossible"
    # Format de .pgpass : « : » et « \ » s'échappent par « \ ».
    escaped=$(printf '%s' "$password" | sed -e 's/\\/\\\\/g' -e 's/:/\\:/g' && printf x)
    escaped=${escaped%x}
    (umask 077 && printf '*:*:*:*:%s\n' "$escaped" > "$PASSDIR/pgpass") || die "fichier de mots de passe impossible"
    PGPASSFILE="$PASSDIR/pgpass"
    export PGPASSFILE
    unset password escaped
  fi
  unset PGPASSWORD
  if [ -n "${SYNALYSE_DATABASE_CA_FILE:-}" ]; then
    case "$CONNINFO" in
      *sslmode=verify-*) PGSSLROOTCERT=$SYNALYSE_DATABASE_CA_FILE; export PGSSLROOTCERT ;;
    esac
  fi
}

cleanup() {
  [ -n "$PASSDIR" ] && rm -rf -- "$PASSDIR"
  PASSDIR=
}

# Instant UTC au format RFC 3339, à la seconde.
now_rfc3339() {
  date -u +%Y-%m-%dT%H:%M:%SZ
}
