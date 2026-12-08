#!/usr/bin/env bash
# Fail if Rust source contains SQL text. Queries live in .sql files (constitution VIII).
# Usage: tools/checks/no-sql-in-code.sh [file.rs ...]
#   No args: scan all tracked *.rs files, except tools/checks/testdata/.
#
# Rules (exit 1, print file:line):
#   1. Inline query APIs: query!, query_as!, query_scalar!, *_unchecked!, sqlx::query(,
#      sqlx::query_as(, sqlx::query_scalar(, raw_sql(, .execute/.fetch*( with a literal.
#      Allowed: query_file!, query_file_as!, query_file_scalar! (and _unchecked).
#   2. SQL statements inside string literals (case-insensitive): SELECT..FROM, INSERT INTO,
#      UPDATE x SET, DELETE FROM, CREATE|ALTER|DROP TABLE|INDEX|ROLE|DATABASE|POLICY,
#      GRANT..ON|TO, REVOKE..ON|FROM, WITH x AS (, SET app., set_config(.
#      Covers "..." and r#"..."# literals, also over many lines. Covers format!("SELECT ...").
# Ignored: line comments, block comments, char literals.
# Escape hatch: trailing "// sql-check: allow <reason>" on the line where the literal ends.
#   A marker without a reason fails.
# Limits: simple lexer. No macro expansion, no nested block comments, no byte-string
#   special cases. Keyword rules need the full statement shape (e.g. SELECT and FROM).
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"

if [ "$#" -gt 0 ]; then
  files=("$@")
else
  cd "$root"
  mapfile -t files < <(git ls-files '*.rs' | grep -v '^tools/checks/testdata/' || true)
fi
[ "${#files[@]}" -gt 0 ] || { echo "no-sql-in-code: no Rust files"; exit 0; }

fail=0
for f in "${files[@]}"; do
  awk -v file="$f" '
  function is_id(ch) { return ch ~ /[A-Za-z0-9_]/ }
  function add(ln, msg) { pend[++np] = file ":" ln ": " msg }
  function check_lit(s, ln,   t) {
    t = tolower(s); gsub(/[[:space:]]+/, " ", t)
    if (t ~ /(^|[^a-z0-9_])select .*[^a-z0-9_]from[^a-z0-9_]/ ||
        t ~ /(^|[^a-z0-9_])insert into[^a-z0-9_]/ ||
        t ~ /(^|[^a-z0-9_])update [^ ]+ set[^a-z0-9_]/ ||
        t ~ /(^|[^a-z0-9_])delete from [^ ]+( where| using| returning|;)? ?$/ ||
        t ~ /(^|[^a-z0-9_])delete from [^ ]+ (where|using|returning)[^a-z0-9_]/ ||
        t ~ /(^|[^a-z0-9_])(create|alter|drop) (unique )?(table|index|role|database|policy)[^a-z0-9_]/ ||
        t ~ /(^|[^a-z0-9_])grant (all|select|insert|update|delete|usage|execute|connect|create|references|trigger|truncate)[ ,].* (on|to) / ||
        t ~ /(^|[^a-z0-9_])revoke (all|select|insert|update|delete|usage|execute|connect|create|references|trigger|truncate)[ ,].* (on|from) / ||
        t ~ /(^|[^a-z0-9_])with [a-z0-9_]+ as ?\(/ ||
        t ~ /(^|[^a-z0-9_])set app\./ ||
        t ~ /set_config ?\(/)
      add(ln, "SQL text in string literal; move it to a .sql file")
  }
  function check_code(c, ln,   t) {
    t = tolower(c)
    if (t ~ /(^|[^a-z0-9_])query(_as|_scalar)?(_unchecked)?! ?\(/ ||
        t ~ /sqlx::query(_as|_scalar)?(::<.*>)? ?\(/ ||
        t ~ /(^|[^a-z0-9_])raw_sql ?\(/ ||
        t ~ /\.(execute|fetch|fetch_one|fetch_all|fetch_optional) ?\( ?&?"/)
      add(ln, "inline query API; use query_file!/query_file_as! with a .sql file")
  }
  BEGIN { mode = 0 }
  {
    np = 0; code = ""; marker = ""; n = length($0); i = 1
    while (i <= n) {
      c = substr($0, i, 1); c2 = substr($0, i, 2)
      if (mode == 0) {
        if (c2 == "//") { marker = substr($0, i); break }
        if (c2 == "/*") { mode = 3; i += 2; continue }
        if (c == "r" && (i == 1 || !is_id(substr($0, i - 1, 1)) || substr($0, i - 1, 1) == "b")) {
          j = i + 1; h = 0
          while (substr($0, j, 1) == "#") { h++; j++ }
          if (substr($0, j, 1) == "\"") { mode = 2; hashes = h; lit = ""; lstart = NR; code = code "\""; i = j + 1; continue }
        }
        if (c == "\"") { mode = 1; lit = ""; lstart = NR; code = code "\""; i++; continue }
        if (c == "\x27") {
          if (substr($0, i + 2, 1) == "\x27") { i += 3; continue }
          if (substr($0, i + 1, 1) == "\\" && substr($0, i + 3, 1) == "\x27") { i += 4; continue }
        }
        code = code c; i++
      } else if (mode == 1) {
        if (c == "\\") { lit = lit substr($0, i, 2); i += 2; continue }
        if (c == "\"") { mode = 0; code = code "\""; check_lit(lit, lstart); i++; continue }
        lit = lit c; i++
      } else if (mode == 2) {
        if (c == "\"") {
          ok = 1
          for (k = 1; k <= hashes; k++) if (substr($0, i + k, 1) != "#") { ok = 0; break }
          if (ok) { mode = 0; code = code "\""; check_lit(lit, lstart); i += 1 + hashes; continue }
        }
        lit = lit c; i++
      } else {
        if (c2 == "*/") { mode = 0; i += 2; continue }
        i++
      }
    }
    if (mode == 1 || mode == 2) lit = lit " "
    check_code(code, NR)
    if (marker ~ /sql-check: allow/) {
      if (marker ~ /sql-check: allow[ \t]+[^ \t]/) np = 0
      else add(NR, "sql-check: allow needs a reason")
    }
    for (k = 1; k <= np; k++) { print pend[k]; bad = 1 }
  }
  END { exit bad }' "$f" || fail=1
done

if [ "$fail" -ne 0 ]; then
  echo "no-sql-in-code: FAILED. Put SQL in services/*/queries/*.sql and use query_file!." >&2
  exit 1
fi
echo "no-sql-in-code: OK (${#files[@]} files)"
