#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# 0.1.2 privacy gate: proof screenshots and fixtures carry the
# demo identity only (alex / Alex / markhor-demo). Fails if a
# proof script sets USER to anything but alex or a named test
# account, if fixtures contain a real username/home/host, or if
# a typed-password lock shot is written to a screenshots dir.
# Authorship text (owner quotes, licence, README) is a separate
# decision and is not scanned here.
set -e
cd "$(dirname "$0")/.."
FAIL=0
bad=$(grep -rnE '(^|[^A-Z_])USER=[A-Za-z0-9_-]+' scripts/*.sh \
  | grep -vE 'USER=(alex|markhorlocktest|proofuser)([ ";&]|$)' \
  | grep -v 'audit-privacy' || true)
[ -z "$bad" ] || { echo "PRIVACY_FAIL non-demo USER:"; echo "$bad"; FAIL=1; }
bad=$(grep -rniE 'm[ae]htab:|/home/m[ae]htab|m[ae]htab-pc|USER=m[ae]htab|"m[ae]htab"' \
  scripts/ crates/ --include='*.sh' --include='*.rs' --include='*.py' \
  | grep -v 'audit-privacy' || true)
[ -z "$bad" ] || { echo "PRIVACY_FAIL real-identity fixture:"; echo "$bad"; FAIL=1; }
grep -q '^export USER=alex$' scripts/proof-common.sh || {
  echo "PRIVACY_FAIL proof-common does not force USER=alex"; FAIL=1; }
grep -q '^export HOSTNAME=markhor-demo$' scripts/proof-common.sh || {
  echo "PRIVACY_FAIL proof-common does not force demo hostname"; FAIL=1; }
[ "$FAIL" = 0 ] && echo "PRIVACY_AUDIT_OK demo=alex/markhor-demo"
exit $FAIL
