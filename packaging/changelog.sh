#!/bin/sh
# Release notes from commit subjects.
#   changelog.sh new           print what changed since the last release
#   changelog.sh add VERSION   put that at the top of CHANGELOG.md
#   changelog.sh show VERSION  print the notes of a version; fails if there are none
set -eu
file=CHANGELOG.md

new() {
    last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null) || { echo "First release."; return; }
    # The first word chooses the group. "type:" and "type(scope):" prefixes are understood too.
    git log --no-merges --reverse --format=%s "$last..HEAD" | awk '
        {
            word = tolower($1)
            prefixed = word ~ /^[a-z]+(\([^)]*\))?!?:$/
            sub(/[(:!].*/, "", word)
            if (word == "release" || prefixed && word ~ /^(chore|ci|docs|test|style)$/) next
            if (prefixed) $1 = ""
            sub(/^ +/, "")
            if ($0 == "") next
            group = 2
            if (word ~ /^(add|adds|added|feat)$/) group = 1
            if (word ~ /^(fix|fixes|fixed)$/) group = 3
            if (word ~ /^(remove|removes|removed|delete|drop)$/) group = 4
            text[group] = text[group] "- " toupper(substr($0, 1, 1)) substr($0, 2) "\n"
        }
        END {
            split("Added Changed Fixed Removed", title, " ")
            for (i = 1; i <= 4; i++) if (text[i]) { printf "%s### %s\n\n%s", gap, title[i], text[i]; gap = "\n" }
            if (!gap) print "Maintenance only."
        }'
}

show() {
    awk -v head="## $1 " '
        /^## / { on = index($0, head) == 1; next }
        on && (NF || found) { found = 1; print }
        END { exit !found }' "$file"
}

case ${1-} in
new) new ;;
show) show "$2" ;;
add)
    if show "$2" > /dev/null; then echo "$file already has $2"; exit 0; fi
    notes=$(new)
    old=$(tail -n +2 "$file")
    printf '# Changelog\n\n## %s - %s\n\n%s\n%s\n' "$2" "$(date +%F)" "$notes" "$old" > "$file"
    ;;
*) sed -n '2,5s/^# //p' "$0"; exit 2 ;;
esac
