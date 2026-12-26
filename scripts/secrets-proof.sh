#!/bin/bash
# Secret Service proof: drive markhor-secrets on a private
# session bus with gdbus (the same calls libsecret makes),
# and with secret-tool when it is installed. Verifies the
# prompt unlock flow, lock/unlock, no plaintext secret or
# password on disk or in the daemon log, and 0600 perms.
# Usage: scripts/secrets-proof.sh [path-to-markhor-secrets]
set -u
BIN="${1:-target/debug/markhor-secrets}"
[ -x "$BIN" ] || { echo "SECRETS_PROOF_FAIL no binary $BIN"; exit 1; }
BIN="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"

if [ -z "${MARKHOR_SECRETS_PROOF_INNER:-}" ]; then
    MARKHOR_SECRETS_PROOF_INNER=1 exec dbus-run-session -- "$0" "$BIN"
fi

TMP="$(mktemp -d)"
trap 'kill ${DPID:-} 2>/dev/null; rm -rf "$TMP"' EXIT
export MARKHOR_SECRETS_FILE="$TMP/keyring.json"
export MARKHOR_SECRETS_PROMPT_CMD="printf 'proof-keyring-pw\n'"
"$BIN" > "$TMP/daemon.log" 2>&1 &
DPID=$!
fail() { echo "SECRETS_PROOF_FAIL $1"; cat "$TMP/daemon.log"; exit 1; }
D="gdbus call --session --dest org.freedesktop.secrets"
SVC="--object-path /org/freedesktop/secrets --method org.freedesktop.Secret.Service"
sleep 1
grep -q SECRETS_READY "$TMP/daemon.log" || fail "daemon did not start"

OUT=$($D $SVC.OpenSession plain "<''>") || fail "OpenSession"
SESSION=$(echo "$OUT" | sed -n "s/.*objectpath '\([^']*\)'.*/\1/p")
[ -n "$SESSION" ] || fail "no session path in: $OUT"
echo "SECRETS_PROOF session=$SESSION"

# Fresh keyring: CreateCollection returns a Prompt.
OUT=$($D $SVC.CreateCollection \
    "{'org.freedesktop.Secret.Collection.Label': <'Work'>}" work) \
    || fail "CreateCollection"
PROMPT=$(echo "$OUT" | sed -n "s/.*prompt\/\([a-z0-9]*\)'.*/\1/p")
[ -n "$PROMPT" ] || fail "expected prompt, got: $OUT"
$D --object-path "/org/freedesktop/secrets/prompt/$PROMPT" \
    --method org.freedesktop.Secret.Prompt.Prompt "" >/dev/null \
    || fail "Prompt.Prompt"
for i in $(seq 1 50); do
    OUT=$($D $SVC.ReadAlias work)
    COLL=$(echo "$OUT" | sed -n "s/.*objectpath '\([^']*\)'.*/\1/p")
    [ "$COLL" != "/" ] && break
    sleep 0.2
done
[ -n "$COLL" ] && [ "$COLL" != "/" ] || fail "collection never appeared"
echo "SECRETS_PROOF collection=$COLL (via prompt unlock)"

# CreateItem with secret bytes "proof-secret-value".
BYTES=$(printf 'proof-secret-value' | od -An -tu1 | tr -s ' ' '\n' | grep -v '^$' | sed 's/^/byte /' | paste -sd, -)
OUT=$($D --object-path "$COLL" \
    --method org.freedesktop.Secret.Collection.CreateItem \
    "{'org.freedesktop.Secret.Item.Label': <'Proof'>, 'org.freedesktop.Secret.Item.Attributes': <{'service': 'proof', 'user': 'alex'}>}" \
    "(objectpath '$SESSION', [], [$BYTES], 'text/plain')" true) \
    || fail "CreateItem"
ITEM=$(echo "$OUT" | grep -o "objectpath '[^']*'" | head -1 | sed "s/objectpath '//;s/'//")
[ -n "$ITEM" ] && [ "$ITEM" != "/" ] || fail "no item in: $OUT"
echo "SECRETS_PROOF item=$ITEM"

OUT=$($D $SVC.SearchItems "{'service': 'proof'}") || fail "SearchItems"
echo "$OUT" | grep -q "$ITEM" || fail "search missed item: $OUT"
OUT=$($D $SVC.GetSecrets "[objectpath '$ITEM']" "$SESSION") || fail "GetSecrets"
echo "SECRETS_PROOF getsecrets=$OUT"

# Lock: secret must be refused; Unlock via prompt restores.
$D $SVC.Lock "[objectpath '$COLL']" >/dev/null || fail "Lock"
if $D $SVC.GetSecrets "[objectpath '$ITEM']" "$SESSION" >/dev/null 2>&1; then
    fail "GetSecrets succeeded while locked"
fi
echo "SECRETS_PROOF locked-refusal ok"
OUT=$($D $SVC.Unlock "[objectpath '$ITEM']") || fail "Unlock"
PROMPT=$(echo "$OUT" | sed -n "s/.*prompt\/\([a-z0-9]*\)'.*/\1/p")
[ -n "$PROMPT" ] || fail "expected unlock prompt, got: $OUT"
$D --object-path "/org/freedesktop/secrets/prompt/$PROMPT" \
    --method org.freedesktop.Secret.Prompt.Prompt "" >/dev/null || fail "unlock Prompt"
sleep 2
OUT=$($D $SVC.SearchItems "{'service': 'proof'}") || fail "SearchItems after unlock"
echo "$OUT" | grep -qF "([objectpath" || fail "still locked after unlock: $OUT"
echo "SECRETS_PROOF unlock-via-prompt ok"

# secret-tool round-trip when available (libsecret client).
if command -v secret-tool >/dev/null; then
    printf 'tool-secret' | secret-tool store --label='Proof Tool' service prooftool \
        || fail "secret-tool store"
    GOT=$(secret-tool lookup service prooftool) || fail "secret-tool lookup"
    [ "$GOT" = "tool-secret" ] || fail "secret-tool lookup mismatch"
    secret-tool clear service prooftool || fail "secret-tool clear"
    echo "SECRETS_PROOF secret-tool round-trip ok"
else
    echo "SECRETS_PROOF secret-tool not installed; gdbus round-trip only"
fi

# Security checks: no plaintext secret/password on disk or
# in logs; keyring file 0600.
grep -q "proof-secret-value" "$MARKHOR_SECRETS_FILE" && fail "plaintext secret on disk"
grep -q "proof-keyring-pw" "$MARKHOR_SECRETS_FILE" && fail "plaintext password on disk"
grep -q "proof-secret-value" "$TMP/daemon.log" && fail "secret in daemon log"
grep -q "proof-keyring-pw" "$TMP/daemon.log" && fail "password in daemon log"
MODE=$(stat -c %a "$MARKHOR_SECRETS_FILE")
[ "$MODE" = "600" ] || fail "keyring mode $MODE != 600"
echo "SECRETS_PROOF no-plaintext + mode600 ok"
echo "SECRETS_PROOF_OK"
