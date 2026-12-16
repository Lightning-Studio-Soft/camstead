#ifndef RUNNER_FIREWALL_RULES_H_
#define RUNNER_FIREWALL_RULES_H_

#include <windows.h>

#include <netfw.h>
#include <wrl/client.h>

#include <optional>
#include <string>
#include <vector>

// Windows Firewall's rules for the desktop hub (ADR 0109). The app runs
// itself as an administrator with `--add-firewall-rules <tcp> <udp>` (one
// UAC prompt that names Camstead, not cmd or netsh); that copy adds the two
// inbound rules through the Firewall API and exits.

// The rules' name: the installer's uninstaller removes them by this name and
// the program's path (app/release/camstead.iss).
extern const wchar_t* const kFirewallRuleName;
extern const char* const kAddFirewallRulesArg;
extern const char* const kRemoveFirewallRulesArg;

struct FirewallPorts {
  int tcp;
  int udp;
};

// The ports when the arguments (after the program) are exactly
// `--add-firewall-rules <tcp> <udp>`, each a port from 1 to 65535 in plain
// digits; nullopt for anything else.
std::optional<FirewallPorts> ParseAddFirewallRules(
    const std::vector<std::string>& args);

// True when the arguments are exactly `--remove-firewall-rules`: the
// uninstaller (app/release/camstead.iss) runs the installed app so, as an
// administrator, to remove this program's rules.
bool ParseRemoveFirewallRules(const std::vector<std::string>& args);

// The parameters the app passes to its elevated copy.
std::wstring AddFirewallRulesParameters(const FirewallPorts& ports);

// One inbound allow rule for `program` on `port`, Private networks only.
// Not added anywhere yet.
Microsoft::WRL::ComPtr<INetFwRule> MakeFirewallRule(const std::wstring& program,
                                                    NET_FW_IP_PROTOCOL protocol,
                                                    int port);

// A rule of this app's name for `program` (its path compared without
// case); another copy's rules and other apps' aren't.
bool IsOwnFirewallRule(INetFwRule* rule, const std::wstring& program);

// Removes this name's rules for `program` only. Needs an administrator and
// COM on this thread. 0 when none is left.
int RemoveFirewallRules(const std::wstring& program);

// Removes `program`'s earlier rules of this name, then adds TCP and UDP for
// `program`. Needs an administrator and COM on this thread. 0 when both
// rules are in place.
int AddFirewallRules(const std::wstring& program, const FirewallPorts& ports);

#endif  // RUNNER_FIREWALL_RULES_H_
