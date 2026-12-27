#!/usr/bin/env bash
set -euo pipefail

review_sh="$(cd "$(dirname "$0")" && pwd)/ai-review.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0
assert_eq() {
  local label=$1 got=$2 want=$3
  if [ "$got" != "$want" ]; then
    echo "FAIL $label: got '$got', want '$want'" >&2
    failed=1
  fi
}

assert_contains() {
  local label=$1 file=$2 needle=$3
  if ! grep -qF -- "$needle" "$file"; then
    echo "FAIL $label: expected '$needle' in $file" >&2
    failed=1
  fi
}

assert_not_contains() {
  local label=$1 file=$2 needle=$3
  if grep -qF -- "$needle" "$file"; then
    echo "FAIL $label: did not expect '$needle' in $file" >&2
    failed=1
  fi
}

cat >"$work/AGENTS.md" <<'EOF'
# Test rules
- No secrets in environment.
EOF

cat >"$work/pr.diff" <<'EOF'
diff --git a/Cargo.lock b/Cargo.lock
index 1111111..2222222 100644
--- a/Cargo.lock
+++ b/Cargo.lock
@@ -1 +1 @@
-old-lock-line
+new-lock-line
diff --git a/nix/services/demo/default.nix b/nix/services/demo/default.nix
index 3333333..4444444 100644
--- a/nix/services/demo/default.nix
+++ b/nix/services/demo/default.nix
@@ -1 +1 @@
-old-nix-line
+new-nix-line
EOF

cat >"$work/meta.json" <<'EOF'
{"number": 42, "title": "demo: update config", "body": "Small change.", "headRefOid": "abcdef0123456789"}
EOF

# Mock hermes binary that records its sandbox environment, config, and prompt.
{
  printf '#!%s\n' "$(command -v bash)"
  cat <<'EOF'
set -euo pipefail
dump="${MOCK_DUMP:?}"
{
  printf 'GH_TOKEN=%s\n' "${GH_TOKEN:-UNSET}"
  printf 'GITHUB_TOKEN=%s\n' "${GITHUB_TOKEN:-UNSET}"
  printf 'AI_REVIEW_API_KEY=%s\n' "${AI_REVIEW_API_KEY:-UNSET}"
  printf 'NEO_HERMES_LLM_API_KEY=%s\n' "${NEO_HERMES_LLM_API_KEY:-UNSET}"
  printf 'OPENROUTER_API_KEY=%s\n' "${OPENROUTER_API_KEY:-UNSET}"
  printf 'GOOGLE_CLOUD_PROJECT=%s\n' "${GOOGLE_CLOUD_PROJECT:-UNSET}"
  printf 'GOOGLE_CLOUD_LOCATION=%s\n' "${GOOGLE_CLOUD_LOCATION:-UNSET}"
  printf 'GCP_CREDS_EXISTS=%s\n' "$([ -n "${GOOGLE_APPLICATION_CREDENTIALS:-}" ] && [ -f "$GOOGLE_APPLICATION_CREDENTIALS" ] && echo yes || echo no)"
  printf 'AUTH_JSON_EXISTS=%s\n' "$([ -f "$HERMES_HOME/auth.json" ] && echo yes || echo no)"
  printf 'CWD_EMPTY=%s\n' "$([ -z "$(ls -A .)" ] && echo yes || echo no)"
  printf 'ARGS=%s\n' "$*"
} >"$dump/env.txt"
cp "$HERMES_HOME/config.yaml" "$dump/config.yaml"

# Copy the prompt passed via --query-file.
while [ "$#" -gt 0 ]; do
  if [ "$1" = "--query-file" ]; then
    cp "$2" "$dump/prompt.md"
    break
  fi
  shift
done

printf 'No issues found against AGENTS.md.\n\nsession_id: mock-123\n'
EOF
} >"$work/mock-hermes"
chmod +x "$work/mock-hermes"

# 1. Custom provider (e.g. Google AI Studio Gemini OpenAI-compatible endpoint).
mkdir -p "$work/dump1"
GH_TOKEN="secret-gh" GITHUB_TOKEN="secret-github" \
AI_REVIEW_PROVIDER="custom" \
AI_REVIEW_BASE_URL="https://generativelanguage.googleapis.com/v1beta/openai/" \
AI_REVIEW_MODEL="gemini-2.5-pro" \
AI_REVIEW_API_KEY="gem-key-1" \
MOCK_DUMP="$work/dump1" \
  bash "$review_sh" \
    --rules "$work/AGENTS.md" \
    --diff "$work/pr.diff" \
    --meta "$work/meta.json" \
    --hermes-bin "$work/mock-hermes" \
    --out "$work/out1.md"

assert_contains "tokens stripped GH_TOKEN" "$work/dump1/env.txt" "GH_TOKEN=UNSET"
assert_contains "tokens stripped GITHUB_TOKEN" "$work/dump1/env.txt" "GITHUB_TOKEN=UNSET"
assert_contains "raw key stripped" "$work/dump1/env.txt" "AI_REVIEW_API_KEY=UNSET"
assert_contains "custom key mapped" "$work/dump1/env.txt" "NEO_HERMES_LLM_API_KEY=gem-key-1"
assert_contains "empty sandbox cwd" "$work/dump1/env.txt" "CWD_EMPTY=yes"
assert_contains "toolsets disabled" "$work/dump1/config.yaml" "toolsets: []"
assert_contains "base_url written" "$work/dump1/config.yaml" "generativelanguage.googleapis.com"
assert_contains "key_env written" "$work/dump1/config.yaml" 'key_env: "NEO_HERMES_LLM_API_KEY"'
assert_contains "prompt has rules" "$work/dump1/prompt.md" "No secrets in environment."
assert_contains "prompt has nix diff" "$work/dump1/prompt.md" "new-nix-line"
assert_not_contains "lockfile diff stripped" "$work/dump1/prompt.md" "new-lock-line"
assert_contains "sticky marker" "$work/out1.md" "<!-- neo-ai-review -->"
assert_contains "commit hash in footer" "$work/out1.md" "abcdef01"
assert_not_contains "session_id stripped" "$work/out1.md" "session_id:"

# 2. OpenRouter provider.
mkdir -p "$work/dump2"
AI_REVIEW_PROVIDER="openrouter" \
AI_REVIEW_MODEL="google/gemini-2.5-pro" \
AI_REVIEW_API_KEY="or-key-2" \
MOCK_DUMP="$work/dump2" \
  bash "$review_sh" \
    --rules "$work/AGENTS.md" \
    --diff "$work/pr.diff" \
    --hermes-bin "$work/mock-hermes" \
    --out "$work/out2.md"
assert_contains "openrouter key mapped" "$work/dump2/env.txt" "OPENROUTER_API_KEY=or-key-2"

# 3. Vertex AI (Google Cloud credentials JSON).
mkdir -p "$work/dump3"
AI_REVIEW_PROVIDER="vertex" \
AI_REVIEW_MODEL="gemini-2.5-pro" \
AI_REVIEW_GCP_PROJECT="my-gcp-proj" \
AI_REVIEW_GCP_CREDENTIALS='{"type":"service_account"}' \
MOCK_DUMP="$work/dump3" \
  bash "$review_sh" \
    --rules "$work/AGENTS.md" \
    --diff "$work/pr.diff" \
    --hermes-bin "$work/mock-hermes" \
    --out "$work/out3.md"
assert_contains "vertex project" "$work/dump3/env.txt" "GOOGLE_CLOUD_PROJECT=my-gcp-proj"
assert_contains "vertex location default" "$work/dump3/env.txt" "GOOGLE_CLOUD_LOCATION=global"
assert_contains "vertex creds file created" "$work/dump3/env.txt" "GCP_CREDS_EXISTS=yes"

# 4. Hermes OAuth provider (auth.json).
mkdir -p "$work/dump4"
AI_REVIEW_PROVIDER="openai-codex" \
AI_REVIEW_AUTH_JSON='{"providers":{}}' \
MOCK_DUMP="$work/dump4" \
  bash "$review_sh" \
    --rules "$work/AGENTS.md" \
    --diff "$work/pr.diff" \
    --hermes-bin "$work/mock-hermes" \
    --out "$work/out4.md"
assert_contains "auth.json written" "$work/dump4/env.txt" "AUTH_JSON_EXISTS=yes"

[ "$failed" = 0 ]
echo "ai review script ok"
