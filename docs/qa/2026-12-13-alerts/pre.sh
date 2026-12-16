#!/bin/zsh -l
# pre.sh fg|bg|killed: puts the Camstead app in front, behind Settings, or ends it.
export DEVELOPER_DIR=/Applications/Xcode-27.1.app/Contents/Developer
S=$(cat ~/camstead-qa/qa/sim.udid)
case $1 in
fg) xcrun simctl launch $S com.mycamstead.app > /dev/null ;;
bg) xcrun simctl launch $S com.mycamstead.app > /dev/null; sleep 3; xcrun simctl launch $S com.apple.Preferences > /dev/null ;;
killed) xcrun simctl terminate $S com.mycamstead.app 2>/dev/null; sleep 1; xcrun simctl launch $S com.apple.Preferences > /dev/null ;;
esac
sleep 3
echo "app $1"
