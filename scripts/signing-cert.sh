#!/bin/sh
# Creates "Noren Local Signing", a self-signed code-signing certificate in the login keychain,
# for scripts/bundle.sh. macOS ties Noren.app's permissions (Accessibility, Screen Recording,
# Location) to its signature: with an ad-hoc signature every rebuild looks like a new app and
# loses them; with this certificate rebuilds keep them. Run once per Mac.
set -eu

NAME="Noren Local Signing"
KEYCHAIN="$HOME/Library/Keychains/login.keychain-db"

if security find-certificate -c "$NAME" "$KEYCHAIN" >/dev/null 2>&1; then
    echo "$NAME already exists"
    exit 0
fi

DIR=$(mktemp -d)
trap 'rm -rf "$DIR"' EXIT

cat >"$DIR/cert.cnf" <<EOF
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = $NAME
[ext]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
EOF

openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
    -config "$DIR/cert.cnf" -keyout "$DIR/key.pem" -out "$DIR/cert.pem" 2>/dev/null
# The keychain only reads PKCS#12 with the old SHA-1/3DES algorithms.
PASS=$(openssl rand -hex 16)
openssl pkcs12 -export -inkey "$DIR/key.pem" -in "$DIR/cert.pem" -name "$NAME" \
    -certpbe PBE-SHA1-3DES -keypbe PBE-SHA1-3DES -macalg sha1 \
    -passout "pass:$PASS" -out "$DIR/cert.p12"
# Only codesign may use the key without asking.
security import "$DIR/cert.p12" -k "$KEYCHAIN" -P "$PASS" -T /usr/bin/codesign
echo "created $NAME"
