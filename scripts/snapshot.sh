#!/usr/bin/env bash
# Render every scene headless and check the element trees. No display server needed.
# Usage: scripts/snapshot.sh [out-dir]   (default: out/)
#   SNAPSHOT_COMPARE=0   skip the comparison with the references in snapshots/
#   SNAPSHOT_JOBS=<n>    render n scenes at a time (default: one for each processor)
# The renders are listed first and run side by side; the checks of what they show come after.
set -euo pipefail
out="${1:-out}"
mkdir -p "$out"
# The CPU painter draws the same pixels on every machine, so the renders can be held against the
# references in snapshots/ (see the end). SNAPSHOT_COMPARE=0 skips that check.
export RUNE_CPU_FIRST="${RUNE_CPU_FIRST:-only}"
cargo build -p mm-app
bin=target/debug/mm-app

# Each render's messages and temp folder, gone when the script ends, along with any render still
# running if it is stopped.
work=$(mktemp -d "${TMPDIR:-/tmp}/mindmirror-snapshot.XXXXXX")
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
trap 'exit 130' INT TERM

fail() {
  echo "snapshot: $*" >&2
  exit 1
}

# ---- Rendering ----

# The renders to make, one a line: <kind> <size> <scene> <name> <switch>.
renders=()

# shot_as <kind> <size> <scene> <name> [VAR=1 | <script>.json]: queue a render of <scene> as $out/<name>.png (a
# picture at 2x, <kind> png), $out/<name>.json (the element tree, <kind> tree) or both. <size> is
# the window's, as 1000x980, or - for the app's own. VAR=1 sets a switch for that render; a .json
# file there is a script of scrolls and presses to play first.
shot_as() {
  local kind
  for kind in png tree; do
    if [ "$1" = "$kind" ] || [ "$1" = both ]; then
      renders+=("$kind $2 $3 $4 ${5:--}")
    fi
  done
}

# shot <kind> <size> <scene>...: queue renders of scenes under their own names.
shot() {
  local kind=$1 size=$2 scene
  shift 2
  for scene in "$@"; do
    shot_as "$kind" "$size" "$scene" "$scene"
  done
}

# render <kind> <size> <scene> <name> <switch>: make one queued render. The app's messages go to
# a file; a render that fails, or writes nothing, leaves a note saying so with those messages.
# Scenes that write a notes folder write it under the system temp folder, so each render gets a
# temp folder to itself.
render() {
  local kind=$1 size=$2 scene=$3 name=$4 switch=$5 file flag log status
  if [ "$kind" = png ]; then
    file="$out/$name.png" flag=--snap
  else
    file="$out/$name.json" flag=--tree
  fi
  log="$work/${file##*/}"
  mkdir -p "$log.tmp"
  set -- --scene "$scene" --settle
  if [ "$kind" = png ]; then set -- "$@" --scale 2; fi
  if [ "$size" != - ]; then set -- "$@" --size "$size"; fi
  case "$switch" in
    *.json)
      set -- "$@" --script "$switch" --at 1
      switch=-
      ;;
  esac
  # No switch: pass one that is set already, so the command line has the same shape.
  if [ "$switch" = - ]; then switch="RUNE_CPU_FIRST=$RUNE_CPU_FIRST"; fi
  rm -f "$file"
  status=0
  env TMPDIR="$log.tmp" "$switch" "$bin" "$@" "$flag" "$file" 2>"$log.log" || status=$?
  if [ "$status" != 0 ] || [ ! -s "$file" ]; then
    {
      echo "snapshot: rendering the $scene scene to $file failed (exit $status, $(wc -c <"$file" || echo no) bytes):"
      cat "$log.log"
    } >"$log.failed"
  fi
  rm -rf "$log.tmp"
}

# render_all: make every queued render, several at a time, and stop the script if any failed.
# Each worker takes the next render nobody has taken; making a folder is how it takes one.
render_all() {
  local workers w i log
  workers="${SNAPSHOT_JOBS:-$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 2)}"
  case "$workers" in
    '' | 0 | *[!0-9]*) fail "SNAPSHOT_JOBS is '$workers'; it has to be a number from 1 up" ;;
  esac
  echo "snapshot: ${#renders[@]} renders, $workers at a time"
  for ((w = 0; w < workers; w++)); do
    (
      trap - EXIT
      for ((i = 0; i < ${#renders[@]}; i++)); do
        if mkdir "$work/taken.$i" 2>/dev/null; then
          # shellcheck disable=SC2086 # a line of the list is five words
          render ${renders[$i]}
        fi
      done
    ) &
  done
  wait
  # The app prints frame timings (lines starting "rune:") with every render. Anything else it
  # said is worth seeing even when the render worked.
  for log in "$work"/*.log; do
    if [ ! -e "${log%.log}.failed" ] && grep -v '^rune: ' "$log" >"$work/said"; then
      echo "snapshot: the render of $(basename "${log%.log}") said:" >&2
      cat "$work/said" >&2
    fi
  done
  if ls "$work"/*.failed >/dev/null 2>&1; then
    cat "$work"/*.failed >&2
    exit 1
  fi
  # A worker that was killed leaves renders nobody made.
  for ((i = 0; i < ${#renders[@]}; i++)); do
    # shellcheck disable=SC2086
    set -- ${renders[$i]}
    if [ "$1" = png ]; then log="$out/$4.png"; else log="$out/$4.json"; fi
    [ -s "$log" ] || fail "rendering the $3 scene to $log never finished"
  done
}

# ---- Checking an element tree ----
# These take a render's name: its tree is $out/<name>.json. A tree gives each element a "path"
# such as window/sidebar/list/note-0, from the elements' keys; a "/" inside a key is written %2F.

# has <name> <path>: the tree has an element at exactly this path.
has() { grep -q "\"path\": \"$2\"" "$out/$1.json"; }

# has_key <name> <key>: the tree has an element whose path ends in this key.
has_key() { grep -q "\"path\": \"[^\"]*$2\"" "$out/$1.json"; }

# in_preview <name> <key>: a keyed element is inside the card preview.
in_preview() { grep -q "\"path\": \"window/card-preview/[^\"]*$2\"" "$out/$1.json"; }

# need <name> <path>...: every one of these paths is in the tree.
need() {
  local name=$1 path
  shift
  for path in "$@"; do
    has "$name" "$path" || fail "'$path' missing from $out/$name.json"
  done
}

# reject <name> <path> <message>: this path is not in the tree.
reject() {
  if has "$1" "$2"; then fail "$3"; fi
}

# need_key <name> <key>...: for each key, some path in the tree ends in it.
need_key() {
  local name=$1 key
  shift
  for key in "$@"; do
    has_key "$name" "$key" || fail "'$key' missing from the $name element tree"
  done
}

# reject_key <name> <key>: no path in the tree ends in this key.
reject_key() {
  if has_key "$1" "$2"; then fail "'$2' should not be in the $1 element tree"; fi
}

# need_match <name> <pattern> <message>: some line of the tree matches the pattern (grep -E).
need_match() {
  grep -Eq "$2" "$out/$1.json" || fail "$3"
}

# reject_match <name> <pattern> <message>: no line of the tree matches the pattern (grep -E).
reject_match() {
  if grep -Eq "$2" "$out/$1.json"; then fail "$3"; fi
}

# ---- The renders ----

# The empty window.
shot_as both - light empty-light
shot_as both - dark empty-dark
# The setup guide a new install opens on, and the same on a Linux desktop.
shot both - guide guide-dark linux linux-dark
# Settings there: no Homebrew, and a PC's keys.
shot both 1000x860 linux-settings-missing
# A note in every v1 format (headings, lists, tasks, marks, code block).
shot both 1000x980 sample sample-dark
# The formatting toolbar over a note with a quote, underline and strikethrough: glass, and solid
# capsules with Reduce Transparency and with Increase Contrast.
shot both - formats formats-dark
for scene in formats formats-dark; do
  shot_as png - "$scene" "$scene-solid" RUNE_REDUCE_TRANSPARENCY=1
  shot_as png - "$scene" "$scene-contrast" RUNE_INCREASE_CONTRAST=1
done
# The page zoomed (pinch, ⌘+, ⌘−).
shot both 1100x900 zoomed zoomed-dark zoomed-out zoomed-cards
# The list of notes: several, dated, pinned, in folders (the scene writes its notes folder to the
# system temp folder), Delete Folder… and Rename Folder…, Find in Note, the sidebar hidden, a
# search and a save that failed.
shot both - notes notes-dark dated dated-dark pinned pinned-dark folders folders-dark \
  folders-delete folders-rename-dark find find-dark hidden hidden-dark search save-error
# The icon beside the line that's ready to ask.
shot png 900x500 answer-style answer-style-dark answer-style-text answer-style-rich-dark
# An answer block under its ask, in each state (no agent runs; the scene feeds the answer in).
shot png 900x980 ask-waiting ask-streaming ask-done ask-done-dark ask-folded ask-kept \
  ask-stopped ask-error ask-sign-in ask-signing-in ask-crashed ask-follow-up ask-permission \
  ask-permission-dark ask-permission-command ask-permission-long ask-permission-allowed \
  ask-permission-edit
shot tree 900x980 ask-done ask-follow-up ask-sign-in ask-signing-in ask-kept ask-permission \
  ask-permission-command ask-permission-long ask-permission-allowed
# Agent cards: inline in the answer block, in the margin beside the page, and kept in the note.
shot both 1100x900 cards cards-dark cards-margin cards-margin-dark cards-kept
# Tables: in a note, a cell being edited, and in an answer, shown and kept. A Table card.
shot both 1000x800 table table-dark table-editing ask-table ask-table-kept
shot both 1100x900 cards-table cards-table-dark
# A kept card with the agent window open on it, then changed where it is.
shot both 1000x680 card-edit card-edit-dark card-edited card-edited-dark
# The card preview: an answer's inline cards waiting in a floating window under it.
shot both 1100x900 cards-preview cards-preview-dark cards-inserted cards-preview-closed
# A Canvas: an agent's forecast chart drawn by its sandboxed script. The snow scene animates: its
# picture depends on the clock, so it has no reference PNG; the tests check that it moves.
shot both 1100x900 canvas canvas-dark
shot tree 1100x900 canvas-snow
# Images and attachments. The scene writes its notes folder to the system temp folder.
shot both 1000x980 media media-dark
# A click on a picture selects it: a yellow outline.
shot_as png 1000x980 media media-selected scripts/click-picture.json
# A whole-note board, before the user adds the agent's column, and the same note back on its text.
shot both 1200x760 board board-dark board-adding board-adding-dark board-offer board-offer-dark \
  board-text board-zoomed board-zoomed-dark
# Another whole-note view: a page laid out around a picture in the notes folder.
shot both 1200x760 whole-note whole-note-zoomed whole-note-zoomed-dark
# Settings (⌘,), a panel over the note: the agents and the ones to add, an agent's page in each state, the page that adds
# a custom one, and the iCloud section in each state.
shot both 1000x860 settings settings-dark settings-empty settings-agent settings-agent-dark \
  settings-sign-in settings-missing
shot both 1000x980 settings-agent-own settings-agent-edit settings-failed-dark settings-no-usage \
  settings-no-usage-dark settings-unfinished settings-unfinished-dark
shot both 1000x860 settings-custom settings-custom-known settings-custom-testing settings-custom-ready \
  settings-custom-ready-dark settings-custom-failed settings-custom-failed-dark
# In a small window they fill it. With Increase Contrast the panel has a stronger edge.
shot_as both 540x380 settings-agent settings-small
shot_as png 1000x860 settings settings-contrast RUNE_INCREASE_CONTRAST=1
shot_as png 1000x860 settings-dark settings-dark-contrast RUNE_INCREASE_CONTRAST=1
# The iCloud section is at the end of the first page.
for scene in settings-icloud settings-icloud-dark settings-icloud-synced settings-icloud-signed-out; do
  shot_as both 1000x860 "$scene" "$scene" scripts/scroll-settings.json
done
# Settings' Updates section, there too, after a look that found nothing newer. A newer version: the
# line under the notes list, getting it, waiting for an agent, and the line with the list hidden.
for scene in settings-updates settings-updates-dark; do
  shot_as both 1000x860 "$scene" "$scene" scripts/scroll-settings.json
done
shot both - update update-dark update-getting update-waiting update-hidden update-hidden-dark
# @mentions: the picker under the caret, and an ask that mentions an agent and a note.
shot both 900x700 mention mention-dark mention-search mention-ask
# Agents people know and one of the user's own in one note: logos and an emoji, no names.
shot both 760x700 note-agents note-agents-dark
# Slash commands: the menu, a change to the whole note, the agent window a command opens for
# words, and the window /custom opens.
shot both 900x700 commands commands-dark commands-search commands-words commands-own \
  commands-whole-note commands-whole-note-dark agent-window-command agent-window-command-dark \
  custom custom-dark custom-change custom-change-dark
# The agent window a right-click opens, and the one picking an agent with @ opens.
shot both - agent-window agent-window-dark agent-window-follow-up agent-window-mention \
  agent-window-mention-dark
# The model and effort pickers in the agent window: before any choice, and with the longest values.
shot both - agent-window-models agent-window-models-dark agent-window-picks \
  agent-window-picks-dark agent-window-picks-long agent-window-picks-long-dark \
  agent-window-picks-cut
# The agent window over busy content: glass, then solid with Reduce Transparency and with
# Increase Contrast, so the note's text never runs through the window's labels.
for scene in agent-window-busy agent-window-busy-dark; do
  shot png - "$scene"
  shot_as png - "$scene" "$scene-solid" RUNE_REDUCE_TRANSPARENCY=1
  shot_as png - "$scene" "$scene-contrast" RUNE_INCREASE_CONTRAST=1
done
# The History view (⌘Y).
shot both 900x980 history history-dark history-expanded history-empty
# Delete and Recently Deleted. The scenes write their notes folder to the system temp folder.
shot both - deleted trash trash-dark trash-confirm

render_all

# ---- The checks ----

# The empty window: the notes sidebar (bar, search, one row) beside the page and its editor.
for name in empty-light empty-dark; do
  need "$name" window window/sidebar window/sidebar/sidebar-bar/toggle-sidebar \
    window/sidebar/sidebar-bar/new-note window/sidebar/search window/sidebar/list/note-0 \
    window/main/page-bar/note-tools/history window/main/page-bar/note-tools/share \
    window/main/page-bar/format-tools/format-text \
    window/main/page-bar/format-tools/format-checklist window/main/page-bar/format-tools/format-table \
    window/main/page-bar/format-tools/format-attach \
    window/main/page-scroll/page window/main/page-scroll/page/note
done

# The setup guide: a dated note, open on the page.
for scene in guide guide-dark linux linux-dark; do
  need "$scene" window/sidebar/list/group-today window/main/page-scroll/page/edited/edited-line \
    window/main/page-scroll/page/note
done
# Only Linux has the menu button: a Mac has a menu bar.
need_key linux /app-menu
need_key linux-dark /app-menu
reject_key guide /app-menu
reject_match linux-settings-missing 'Homebrew|Terminal|⌘' \
  "the Linux settings name something only a Mac has"

for scene in sample sample-dark; do
  need "$scene" window/main/page-scroll/page/note
done

for scene in formats formats-dark; do
  need "$scene" window/main/page-bar/format-tools/format-text window/main/page-scroll/page/note
done

# Zoomed: the note grows or shrinks and reflows, the sidebar stays.
for scene in zoomed zoomed-dark zoomed-out; do
  need "$scene" window/main/page-scroll/page/note window/sidebar/list
done
need zoomed-cards window/main/page-row/margin
need_match zoomed-cards '"path": "[^"]*ui%2Fpacking"' \
  "the packing card is missing from the zoomed-cards element tree"

# Several notes in the list, the first one open.
for scene in notes notes-dark; do
  for i in 0 1 2 3 4; do
    need "$scene" "window/sidebar/list/note-$i/title" "window/sidebar/list/note-$i/preview"
  done
done

# Notes dated by when they were edited: the list in groups (Today, Yesterday, Previous 7 Days,
# 2023) and the date over the open note.
for scene in dated dated-dark; do
  need "$scene" window/sidebar/list/group-today window/sidebar/list/group-yesterday \
    window/sidebar/list/group-week window/sidebar/list/group-year-2023 \
    window/main/page-scroll/page/edited/edited-line
done

# A pinned note: the Pinned heading at the top of the list, the dated groups under it.
for scene in pinned pinned-dark; do
  need "$scene" window/sidebar/list/group-pinned window/sidebar/list/group-today
done

# Folders: the folder list over the notes, Travel selected and its notes listed.
for scene in folders folders-dark; do
  need "$scene" window/sidebar/folders/folders-heading window/sidebar/folders/folder-all \
    window/sidebar/folders/folder-top window/sidebar/folders/folder-0 \
    window/sidebar/folders/folder-1
done
# Delete Folder… asking first, and Rename Folder…'s field.
need folders-delete window/sidebar/folders/delete-folder-confirm
need folders-rename-dark window/sidebar/folders/rename-folder/rename-folder-name

# Find in Note: the bar over the page's top right corner, the matches marked.
for scene in find find-dark; do
  need "$scene" window/find-bar window/find-bar/find-field/find-query window/find-bar/find-count \
    window/find-bar/find-previous window/find-bar/find-next window/find-bar/find-done
done

# The sidebar hidden: the page takes the window, its buttons move to the page's bar.
for scene in hidden hidden-dark; do
  reject "$scene" window/sidebar "the sidebar is still in the $scene element tree"
  need "$scene" window/main/page-bar/toggle-sidebar window/main/page-bar/new-note \
    window/main/page-scroll/page/note
done
# A search: the list shows only the notes that match.
need search window/sidebar/search/query window/sidebar/list/note-3
reject search window/sidebar/list/note-1 "the search still lists Groceries"
# A save that failed: a line under the search field says so.
need save-error window/sidebar/save-status

# An answer block: its parts, the sign-in buttons, and no block once the answer is kept.
for scene in ask-done ask-follow-up; do
  for key in block body keep keep-menu discard fold; do
    need_key "$scene" "answer:1%2F$key"
  done
done
need_key ask-sign-in answer:1%2Fsign-in-0 answer:1%2Fsign-in-1 answer:1%2Fretry \
  answer:1%2Fagent-settings
need_key ask-signing-in answer:1%2Fsigning-in answer:1%2Fcancel-sign-in
reject_match ask-kept 'answer:1%2Fblock"' "a kept answer still shows its block"
# A permission request: a card in the block with its buttons. Always only for an edit in the
# notes folder, never for a command; a long command has Show all and no Allow until it's shown.
p="answer:1%2Fpermission-1%2F"
need_key ask-permission "${p}what" "${p}detail" "${p}allow" "${p}always" "${p}deny"
need_key ask-permission-command "${p}what" "${p}detail" "${p}allow" "${p}deny"
need_key ask-permission-long "${p}what" "${p}detail" "${p}more" "${p}show-all" "${p}deny"
reject_key ask-permission-command "${p}always"
reject_key ask-permission-long "${p}allow"
reject_key ask-permission-long "${p}always"
reject_match ask-permission-allowed 'answer:1%2Fpermission-1"' \
  "an answered permission card is still drawn"

# Agent cards: the packing card in the answer, the open points in the margin.
for scene in cards cards-dark cards-margin cards-margin-dark cards-kept; do
  need_match "$scene" '"path": "[^"]*ui%2Fpacking"' \
    "the packing card is missing from the $scene element tree"
done
for scene in cards-margin cards-margin-dark cards-kept; do
  need "$scene" window/main/page-row/margin
  need_match "$scene" '"path": "window/main/page-row/margin/[^"]*ui%2Fopen-points"' \
    "the margin card is missing from the $scene margin"
done
reject_match cards-kept 'answer:1%2Fblock"' "a kept answer still shows its block"

# Tables in a note: Markdown pipes read from the file drawn as a grid (the scene's table has a
# stray pipe, as agents write them), a cell being edited with the table's bar, and an answer
# holding a table, shown and kept.
for scene in table table-dark table-editing; do
  need_match "$scene" '"path": "window/main/page-scroll/page/note/table-[0-9]+/grid/r4"' \
    "the note's table is missing a row in $scene"
done
need_match table-editing '"path": "[^"]*/table-cell"' \
  "the cell being edited or the table's bar is missing"
need_match table-editing '"path": "[^"]*/table-bar"' \
  "the cell being edited or the table's bar is missing"
need_match ask-table '"path": "[^"]*answer:1%2Fbody/answer-table-[0-9]+/grid/r3"' \
  "the answer's table is missing"
need_match ask-table-kept '"path": "window/main/page-scroll/page/note/table-[0-9]+/grid/r3"' \
  "the kept table is missing from the note"
# A Table card: a real grid, header and one row per expense.
for scene in cards-table cards-table-dark; do
  need_match "$scene" '"path": "[^"]*ui%2Fexpenses%2Froot/grid/r3"' \
    "the expenses table's last row is missing from the $scene element tree"
done

# A kept card with the agent window open on it (its pencil or a right-click), then changed where
# it is: one card, with the answer that changed it under it.
for scene in card-edit card-edit-dark card-edited card-edited-dark; do
  need_match "$scene" '"path": "window/main/[^"]*card-edit%2Fui%2Fcoin"' \
    "the coin's pencil is missing from $scene"
done
need card-edit window/agent-window/ask/agent-window-send
need_match card-edited 'answer:1%2Fblock"' "the answer that changed the coin is missing"

# The card preview: each card waits with Insert until it's inserted; one inserted card sits in the
# note above the preview; a closed preview leaves Show cards.
for scene in cards-preview cards-preview-dark; do
  need "$scene" window/card-preview/head/card-preview-insert-all
  for key in 'card-preview%2Fui%2Fexpense%2Finsert' 'card-preview%2Fui%2Fcategory%2Finsert' 'ui%2Fexpense%2Fwhat'; do
    in_preview "$scene" "$key" || fail "$key missing from the preview in $scene"
  done
done
in_preview cards-inserted 'card-preview%2Fui%2Fcategory' ||
  fail "the card left to insert is missing from the preview"
reject_match cards-inserted '"path": "window/card-preview/[^"]*ui%2Fexpense"' \
  "an inserted card is still in the preview"
need_match cards-inserted '"path": "window/main/[^"]*ui%2Fexpense"' \
  "the inserted card is missing from the note"
reject cards-preview-closed window/card-preview "a closed preview still shows"
need_match cards-preview-closed 'answer:1%2Fshow-cards"' "a closed preview has no Show cards"

# A Canvas draws, with no error in its place.
for scene in canvas canvas-dark; do
  need_match "$scene" 'ui%2Fforecast%2Froot"' \
    "the forecast canvas is missing from the $scene element tree"
  reject_match "$scene" 'ui%2Fforecast%2Froot%2Ferror' \
    "the forecast canvas shows an error in $scene"
done
need_match canvas-snow 'ui%2Fsnow%2Froot"' "the snow canvas is missing or shows an error"
reject_match canvas-snow 'ui%2Fsnow%2Froot%2Ferror' "the snow canvas is missing or shows an error"

# Images and attachments: two images drawn full width (one smaller than the page), a file chip,
# and a missing image and file drawn as quiet chips.
for scene in media media-dark; do
  need "$scene" window/main/page-scroll/page/note
  for label in "Image: Sea view.png" "Image: tram ticket.png"; do
    need_match "$scene" "$label" "'$label' missing from $out/$scene.json"
  done
done

# A whole-note board: an agent's layout over a trip note, shown in place of the page, with the
# Text and Board switch in the bar; the same note back on its text; a card being typed.
for scene in board board-dark board-adding board-adding-dark board-zoomed board-zoomed-dark; do
  need "$scene" window/main/page-bar/view/show-text window/main/page-bar/view/show-board
  need_match "$scene" \
    '"path": "window/main/page-scroll/page/board/#[0-9]+/columns/col-2/cards/card-2-0"' \
    "the Done column's card is missing from $out/$scene.json"
done
# Before the user adds the agent's Doing column: the items it moved, with Undo, and the offer.
for scene in board-offer board-offer-dark; do
  need "$scene" window/main/page-scroll/page/board/arranged/undo-arrange \
    window/main/page-scroll/page/board/suggested/use-layout
done
need board-text window/main/page-scroll/page/note window/main/page-bar/view/show-board
reject board-text window/main/page-scroll/page/board "the board still shows on the text"

# A page an agent laid out in place of the text, with its picture.
for scene in whole-note whole-note-zoomed whole-note-zoomed-dark; do
  need_key "$scene" ui%2Fphoto-page%2Fphoto ui%2Fphoto-page%2Fwords
  reject "$scene" window/main/page-scroll/page/note "the text still shows under $scene"
done

# Settings: the user's agents, the ones to add, and the notes folder.
body=window/settings/settings-scroll/settings-body
for scene in settings settings-dark settings-empty; do
  need "$scene" window/settings window/settings/settings-bar/settings-actions/settings-done $body/folder-section
  need_match "$scene" '"path": "[^"]*add-agents/add-custom"' "no Custom Agent to add in $scene"
  reject "$scene" window/settings/settings-bar/settings-nav/settings-back "the first page offers Back"
done
for scene in settings settings-dark; do
  need_match "$scene" '"path": "[^"]*agents/agent-claude-code"' "Claude Code isn't listed"
  need_match "$scene" '"path": "[^"]*agents/agent-codex/sign-in"' "no Sign In beside Codex"
  need_match "$scene" '"path": "[^"]*add-agents/add-grok-build"' "no Grok Build to add"
done
need_match settings-empty '"path": "[^"]*add-agents/add-claude-code"' "no Claude Code to add"
# An agent's page: Back, whether it works, its model, effort and access, how it starts, Remove.
page=window/settings/agent-scroll/settings-body/agent-page
for scene in settings-agent settings-agent-dark settings-agent-own settings-agent-edit settings-sign-in \
  settings-missing settings-failed-dark settings-no-usage settings-no-usage-dark settings-unfinished \
  settings-unfinished-dark; do
  need "$scene" window/settings/settings-bar/settings-nav/settings-back $page/agent-head \
    $page/agent-choices/agent-access/settings-pick-access $page/remove-row
done
for scene in settings-agent settings-agent-dark; do
  need "$scene" $page/agent-choices/agent-model/settings-pick-model \
    $page/agent-choices/agent-effort/settings-pick-effort $page/agent-start
  need_match "$scene" '"path": "[^"]*permissions/rule-0/forget"' "no rule to forget in $scene"
done
need settings-agent-edit $page/agent-fields/agent-command $page/remove-row/remove-confirm
# An agent the user added can show an emoji, and its logo when people know it; a ready-made one
# has its logo.
need settings-agent-own $page/agent-start/emoji-line
need_match settings-agent-own '"path": "[^"]*agent-emoji/logo"' "Gemini CLI doesn't offer its logo"
need_match settings-agent-own '"path": "[^"]*agent-emoji/emoji-8"' "no emoji to pick from"
reject settings-agent $page/agent-start/emoji-line "Claude Code offers an emoji"
need_match settings-sign-in '"path": "[^"]*sign-in-ways/[^"]*sign-in-0"' "no way to sign in"
need settings-missing $page/agent-head/trouble/trouble-hint
need settings-failed-dark $page/agent-head/trouble/agent-output $page/agent-fields/agent-command
for scene in settings-no-usage settings-no-usage-dark; do
  need "$scene" $page/agent-head/trouble/agent-output $page/agent-start
done
for scene in settings-unfinished settings-unfinished-dark; do
  need_match "$scene" '"path": "[^"]*agent-head/trouble/[^"]*complete-start"' "no way to fix it"
done
for scene in settings-agent settings-no-usage settings-missing settings-unfinished; do
  need_match "$scene" '"path": "[^"]*agent-head/[^"]*test-agent"' "no Test button"
done
# A custom agent: nothing to add before a check, Add Agent once it started, Add Anyway if not.
page=window/settings/custom-scroll/settings-body/custom-page
for scene in settings-custom settings-custom-known settings-custom-ready settings-custom-ready-dark \
  settings-custom-failed settings-custom-failed-dark; do
  need "$scene" $page/agent-fields/agent-command $page/agent-fields/agent-name \
    $page/custom-actions/test-custom
done
reject settings-custom $page/custom-actions/add-tested "an agent nobody tested says it's tested"
need settings-custom-testing $page/custom-result $page/custom-actions/stop-custom
for scene in settings-custom-ready settings-custom-ready-dark; do
  need "$scene" $page/custom-actions/add-tested
done
for scene in settings-custom-failed settings-custom-failed-dark; do
  need_match "$scene" '"path": "[^"]*custom-result/trouble/[^"]*agent-said"' "no way to its message"
  need "$scene" $page/custom-actions/add-anyway
done
# Settings' iCloud section: ready to sync, synced (the folder in iCloud Drive), and this Mac not
# signed in (System Settings and Check Again, no Sync).
icloud=$body/icloud-section/icloud-card/icloud-row
for scene in settings-icloud settings-icloud-dark settings-icloud-synced settings-icloud-signed-out; do
  need "$scene" $icloud/icloud-status
done
for scene in settings-icloud settings-icloud-dark; do
  need "$scene" $icloud/icloud-actions/icloud-sync
done
need settings-icloud-synced $icloud/icloud-actions/icloud-sync-now
need settings-icloud-signed-out $icloud/icloud-actions/icloud-open-settings
reject settings-icloud-signed-out $icloud/icloud-actions/icloud-sync \
  "a Mac that isn't signed in to iCloud offers Sync"
# Updates: the section with its switch and Check Now, and the line about a newer version, never
# covering the page.
for scene in settings-updates settings-updates-dark; do
  need "$scene" $body/update-section window/settings/update/update-text
  need_match "$scene" '"path": "[^"]*update-switch"' "no switch for looking by itself in $scene"
  need_match "$scene" '"path": "[^"]*update-version/update-check"' "no Check Now in $scene"
done
for scene in update update-dark update-getting update-waiting; do
  need "$scene" window/sidebar/update/update-act/update-go
done
for scene in update-hidden update-hidden-dark; do
  need "$scene" window/main/update/update-go window/main/update/update-dismiss
done
reject settings $body/update-section "the Updates section shows where the app doesn't update"
reject notes window/sidebar/update "a line about an update shows with nothing to say"
reject settings $body/icloud-section "the iCloud section shows where there's no iCloud"

# @mentions: the picker with agents and notes, narrowed by a query, and gone after the ask, whose
# answer comes from the agent it mentions.
for scene in mention mention-dark mention-search; do
  need "$scene" window/mentions window/mentions/mention-0
done
need mention window/mentions/group-agent window/mentions/group-note
reject mention-search window/mentions/group-agent "the picker still lists agents for @gro"
reject mention-ask window/mentions "the picker is open after the ask"
need_match mention-ask 'Gemini CLI' "the answer doesn't name Gemini CLI"
for scene in note-agents note-agents-dark; do
  need_match "$scene" 'Answer from Trip Scout' "the answer's group doesn't name its agent"
  need_match "$scene" '"label": "Gemini CLI"' "the logo doesn't say it's Gemini CLI"
done

# Slash commands: the whole menu, a search at the end of a line, words after a name, and the
# user's own first.
for scene in commands commands-dark commands-search commands-words commands-own; do
  need "$scene" window/commands/command-list/command-0 window/commands/commands-foot
done
need commands window/commands/command-list/group-make
need commands-own window/commands/command-list/group-yours
reject commands-words window/commands/command-list/command-1 \
  "the menu lists other commands beside the one with words"
# A command that rewrites the whole note: one card with the change, and no Always.
for scene in commands-whole-note commands-whole-note-dark; do
  for key in what detail allow deny; do
    need_match "$scene" "\"path\": \"[^\"]*answer:1%2Fpermission-[0-9]*%2F$key\"" \
      "the card's '$key' missing from the $scene element tree"
  done
  reject_match "$scene" '%2Falways"' "the $scene card offers Always"
done
# The agent window a command opens for words when its line has none.
for scene in agent-window-command agent-window-command-dark; do
  need "$scene" window/agent-window/head/agent-window-command \
    window/agent-window/agent-window-empty-ok
done
# The window /custom opens, for a new command and for changing one of three.
for scene in custom custom-dark custom-change custom-change-dark; do
  need "$scene" window/custom/custom-body/custom-buttons/custom-save
done
need custom-change window/custom/custom-body/custom-buttons/custom-delete \
  window/custom/custom-body/custom-list/own-1
reject custom window/custom/custom-body/custom-buttons/custom-delete "a new command offers Delete"

# The agent window a right-click opens: on a line (a new ask), and on an answer (a follow-up);
# and the one picking an agent with @ opens under the caret.
for scene in agent-window agent-window-dark agent-window-follow-up agent-window-mention \
  agent-window-mention-dark; do
  need "$scene" window/agent-window window/agent-window/head/agent-window-agent \
    window/agent-window/ask/box/agent-window-field window/agent-window/ask/agent-window-send
done
need agent-window-follow-up window/agent-window/head/agent-window-follow-up
reject agent-window window/agent-window/head/agent-window-follow-up \
  "a new ask's window says Follow-up"

# The model and effort picker in the agent window, for an agent that offered models and efforts the
# last time it ran.
pick=window/agent-window/agent-window-pick/agent-window-pick
for scene in agent-window-models agent-window-models-dark; do
  need "$scene" $pick-model $pick-effort
done
# Before any choice (Default, Default, Full access) and with the longest values, the small line
# of pickers under the text box stays inside the window: it wraps, and a too-long value is cut.
for scene in agent-window-picks agent-window-picks-dark agent-window-picks-long \
  agent-window-picks-long-dark agent-window-picks-cut; do
  need "$scene" $pick-model $pick-effort $pick-access
done
# Every agent has the access pop-up; one that offered no models has no model picker.
need agent-window-models $pick-access
need agent-window $pick-access
reject agent-window $pick-model \
  "the agent window shows a model picker for an agent that offered nothing"

# The History view: a note's asks newest first, in place of the page.
history=window/main/page-scroll/page/history
for scene in history history-dark history-expanded history-empty; do
  need "$scene" $history/head/label/title $history/head/close
  reject "$scene" window/main/page-scroll/page/note "the note is still on the page in $scene"
done
for i in 0 1 2; do
  need history "$history/list/entry-$i/question" "$history/list/entry-$i/who/agent" \
    "$history/list/entry-$i/who/meta"
done
# Only the discarded answer (the oldest, listed last) offers Reopen.
need history $history/list/entry-2/actions/reopen
reject history $history/list/entry-1/actions/reopen "a kept answer offers Reopen"
need history-expanded $history/list/entry-2/answer
need history-empty $history/list/empty

# Delete and Recently Deleted: the notes with the Recently Deleted row under them, the trash open
# with its newest note read-only on the page (with an image), and Delete Forever asking first.
need deleted window/sidebar/recently-deleted window/sidebar/list/note-0
for scene in trash trash-dark trash-confirm; do
  need "$scene" window/sidebar/trash/trash-header/back-to-notes \
    window/sidebar/trash/deleted-list/deleted-0 window/sidebar/trash/deleted-list/deleted-2 \
    window/main/page-scroll/page/trash-page/note
  reject "$scene" window/sidebar/list "the notes list is still showing in $scene"
done
need trash window/main/page-scroll/page/trash-page/trash-banner/recover
need trash-confirm window/main/page-scroll/page/trash-page/confirm-delete/delete-forever-confirm

# ---- The references ----

# Every reference in snapshots/ must match its render, pixel for pixel give or take rounding, and
# every render must have a reference: a change to what the window draws refreshes them too.
if [ "${SNAPSHOT_COMPARE:-1}" != 0 ]; then
  "$bin" compare-snapshots snapshots "$out"
  missing=0
  for png in "$out"/*.png; do
    name=$(basename "$png")
    if [ ! -f "snapshots/$name" ]; then
      echo "snapshot: $name has no reference in snapshots/" >&2
      missing=1
    fi
  done
  [ "$missing" = 0 ] || exit 1
fi
echo "snapshot: ok ($out)"
