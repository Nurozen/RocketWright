# Sums a link map by input archive. Reads Apple ld's map (-map) and GNU ld's
# (-Map): bytes of every kept symbol or input section, grouped by the archive
# (or object file) it came from, largest first.
function hex(s,    i, c, n) {
  n = 0
  s = tolower(s)
  for (i = 3; i <= length(s); i++) {
    c = index("0123456789abcdef", substr(s, i, 1))
    if (c == 0) return -1
    n = n * 16 + c - 1
  }
  return n
}
function owner(path) {
  sub(/[\[(].*$/, "", path)            # libX.a(member.o), libX.a[3](member.o)
  sub(/^.*\//, "", path)
  sub(/-[0-9a-f]+\.rlib$/, ".rlib", path)
  if (path ~ /\.rcgu\.o$/) path = "(this binary's own objects)"
  return path
}
/^# Object files:/ { part = "apple-files"; next }
/^# Sections:/ { part = "apple-sections"; next }
/^# Symbols:/ { part = "apple-symbols"; next }
/^# Dead Stripped Symbols:/ { part = "done"; next }
/^Linker script and memory map/ { part = "gnu"; next }
part == "apple-files" && /^\[ *[0-9]+\]/ {
  n = $0; sub(/^\[ */, "", n); sub(/\].*$/, "", n)
  p = $0; sub(/^\[ *[0-9]+\] */, "", p)
  file[n + 0] = owner(p)
  next
}
part == "apple-symbols" && /^0x/ {
  n = $0; sub(/^[^\[]*\[ */, "", n); sub(/\].*$/, "", n)
  bytes[file[n + 0]] += hex($2)
  next
}
# GNU ld: "[name] address size file"; a long name sits on its own line first.
part == "gnu" && NF >= 3 && $(NF - 1) ~ /^0x[0-9a-f]+$/ && $(NF - 2) ~ /^0x[0-9a-f]+$/ && $NF ~ /[\/.]/ {
  if (hex($(NF - 2)) > 0) bytes[owner($NF)] += hex($(NF - 1))
}
END {
  for (k in bytes) if (bytes[k] > 0) printf "%d %s\n", bytes[k], k
}
