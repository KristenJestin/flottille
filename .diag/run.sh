#!/bin/bash
# loops of the named tests, what failed kept
cargo test --locked -p flottille --bin flottille --test group_agents --test group_window_session --test group_window_shell --test group_window_work --no-run --message-format=json > /tmp/built.json || { cargo test --locked -p flottille --bin flottille --test group_agents --test group_window_session --test group_window_shell --test group_window_work --no-run; exit 1; }
bin() { jq -r --arg n "$1" 'select(.reason=="compiler-artifact" and .profile.test and .target.name==$n and .executable!=null)|.executable' /tmp/built.json | tail -1; }
mkdir -p /tmp/out target/tmp
cd crates/flottille
one() { # group test round tag
  local o=/tmp/out/$4-$3.txt
  if timeout 180 "$(bin $1)" --exact "$2" --nocapture > "$o" 2>&1; then echo "$4 $3 ok"; else echo "$4 $3 RED"; fi
}
rounds() { # group test n parallel tag
  seq 1 $3 | xargs -P $4 -I{} bash -c "one $1 $2 {} $5" | sort | awk '{n[$3]++} END {for (k in n) printf "%s:%d ", k, n[k]; print ""}' | sed "s/^/$5: /"
}
export -f one bin
pair() { rounds $1 $2 $3 1 $4-alone; rounds $1 $2 $3 6 $4-loaded; }
pair group_agents bot_provider::a_session_a_bot_and_bot_show_say_the_same_of_the_same_machine ${N:-12} provider
pair group_window_shell window_bot_face::a_message_seen_takes_the_unread_face_away_in_its_row_and_on_its_page ${N:-20} face
pair group_window_shell window_face_maker::surprise_me_keeps_what_is_locked_and_makes_no_twin_of_a_bot_of_another_machine ${N:-20} maker
pair group_window_work window_project_work::a_piece_opens_over_its_page_and_is_left_by_each_way ${N:-20} piece
pair group_window_session window_session_over_bot::two_talks_that_stream_together_keep_their_budget ${N:-20} talks
pair group_window_session window_quotes::quote_goes_with_a_passage_out_of_view_and_comes_back_with_it ${N:-30} quotes
pair group_window_session window::a_repository_s_dialog_offers_the_remote_s_forge_and_saves_it ${N:-20} repository
rounds flottille project_work::tests::a_project_of_500_tickets_answers_within_its_budget 12 1 budget
grep -h "the lists" /tmp/out/budget-*.txt
grep -h "pieces, the page" /tmp/out/talks-*.txt | sed 's/([^)]*)//g' | sort | uniq -c
for tag in provider-alone provider-loaded face-alone face-loaded maker-alone maker-loaded piece-alone piece-loaded talks-alone talks-loaded quotes-alone quotes-loaded repository-alone repository-loaded budget; do
  shown=0
  for f in $(grep -lE "panicked|FAILED" /tmp/out/$tag-*.txt 2>/dev/null); do
    shown=$((shown+1)); [ $shown -gt 3 ] && break
    echo "##### $f"; head -c 24000 $f
  done
done
exit 0
