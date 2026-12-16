#!/bin/zsh
# record_always_test.dart with the camera recording settings read straight
# from it just before and just after (rec_state.sh), in one camera-lock hold.
P=$HOME/dev/camstead/docs/qa/2026-10-17-iphone/private
cd $P
: ${CAM_HOST:?set CAM_HOST, the camera address}
echo "before $(date +%T):"; ./rec_state.sh $CAM_HOST | tee rec_before.txt
./journey.sh record_always integration_test/record_always_test.dart --dart-define=CAM_HOST=$CAM_HOST
rc=$?
sleep 3
echo "after $(date +%T):"; ./rec_state.sh $CAM_HOST | tee rec_after.txt
cmp -s <(tail -1 rec_after.txt) <(tail -1 rec_before.txt) && echo "DIGEST SAME AS BEFORE" || echo "DIGEST DIFFERS FROM BEFORE"
exit $rc
