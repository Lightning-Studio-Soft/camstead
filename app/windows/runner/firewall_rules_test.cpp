// The runner's firewall code without an administrator: the arguments the
// elevated copy takes, and the rules it would add (built, never added).
// Build and run: runner/CMakeLists.txt (runner_tests).

#include <windows.h>

#include <cstdio>
#include <string>
#include <vector>

#include "firewall_rules.h"

namespace {

int failures = 0;

void Check(bool ok, const char* what) {
  std::printf("%s %s\n", ok ? "ok  " : "FAIL", what);
  if (!ok) failures++;
}

bool Rejected(const std::vector<std::string>& args) {
  return !ParseAddFirewallRules(args).has_value();
}

void TestArguments() {
  const auto ports = ParseAddFirewallRules({"--add-firewall-rules", "8443", "8555"});
  Check(ports && ports->tcp == 8443 && ports->udp == 8555,
        "--add-firewall-rules 8443 8555 parses");
  Check(AddFirewallRulesParameters({8443, 8555}) ==
            L"--add-firewall-rules 8443 8555",
        "the parameters the app passes");
  const auto back = ParseAddFirewallRules({"--add-firewall-rules", "1", "65535"});
  Check(back && back->tcp == 1 && back->udp == 65535, "ports 1 and 65535");

  Check(Rejected({}), "no arguments: the app as usual");
  Check(Rejected({"--hidden"}), "--hidden: the app as usual");
  Check(Rejected({"camstead://pair?x=1"}), "a link: the app as usual");
  Check(Rejected({"--add-firewall-rules"}), "no ports");
  Check(Rejected({"--add-firewall-rules", "8443"}), "one port");
  Check(Rejected({"--add-firewall-rules", "8443", "8555", "--hidden"}),
        "anything after the ports");
  Check(Rejected({"--hidden", "--add-firewall-rules", "8443", "8555"}),
        "anything before");
  Check(Rejected({"--add-firewall-rules", "0", "8555"}), "port 0");
  Check(Rejected({"--add-firewall-rules", "8443", "65536"}), "port 65536");
  Check(Rejected({"--add-firewall-rules", "-1", "8555"}), "a sign");
  Check(Rejected({"--add-firewall-rules", "8443 ", "8555"}), "a space");
  Check(Rejected({"--add-firewall-rules", "0x20FB", "8555"}), "hex");
  Check(Rejected({"--add-firewall-rules", "008443", "8555"}), "six digits");
  Check(Rejected({"--add-firewall-rules", "8443", "8555&calc"}), "a command");
  Check(Rejected({"--ADD-FIREWALL-RULES", "8443", "8555"}), "another case");

  Check(ParseRemoveFirewallRules({"--remove-firewall-rules"}),
        "--remove-firewall-rules: the uninstaller's");
  Check(!ParseRemoveFirewallRules({}), "remove: not without it");
  Check(!ParseRemoveFirewallRules({"--remove-firewall-rules", "x"}),
        "remove: nothing after it");
  Check(!ParseRemoveFirewallRules({"--hidden", "--remove-firewall-rules"}),
        "remove: nothing before it");
  Check(!ParseAddFirewallRules({"--remove-firewall-rules"}),
        "remove isn't add");
  Check(!ParseRemoveFirewallRules({"--add-firewall-rules", "8443", "8555"}),
        "add isn't remove");
}

void TestRule(NET_FW_IP_PROTOCOL protocol, int port, const wchar_t* ports,
              const char* what) {
  const std::wstring program = L"C:\\Users\\Zo\u00eb\\data dir \u6771\u4eac\\camstead.exe";
  const auto rule = MakeFirewallRule(program, protocol, port);
  Check(rule != nullptr, what);
  if (rule == nullptr) return;
  BSTR name = nullptr, app = nullptr, local = nullptr;
  long profiles = 0, proto = 0;
  NET_FW_RULE_DIRECTION direction = NET_FW_RULE_DIR_OUT;
  NET_FW_ACTION action = NET_FW_ACTION_BLOCK;
  VARIANT_BOOL enabled = VARIANT_FALSE;
  rule->get_Name(&name);
  rule->get_ApplicationName(&app);
  rule->get_LocalPorts(&local);
  rule->get_Profiles(&profiles);
  rule->get_Protocol(&proto);
  rule->get_Direction(&direction);
  rule->get_Action(&action);
  rule->get_Enabled(&enabled);
  Check(name != nullptr && std::wstring(name) == L"Camstead hub",
        "named Camstead hub (the uninstaller's name)");
  Check(app != nullptr && std::wstring(app) == program,
        "for this program, non-ASCII path kept");
  Check(local != nullptr && std::wstring(local) == ports, "its port");
  Check(profiles == static_cast<long>(NET_FW_PROFILE2_PRIVATE), "Private networks only");
  Check(proto == static_cast<long>(protocol), "its protocol");
  Check(direction == NET_FW_RULE_DIR_IN, "inbound");
  Check(action == NET_FW_ACTION_ALLOW, "allow");
  Check(enabled == VARIANT_TRUE, "enabled");
  ::SysFreeString(name);
  ::SysFreeString(app);
  ::SysFreeString(local);
}

// Which rules the remove path takes (the uninstaller's, and before an
// add): this name for this program only. Built, never added.
void TestOwnRules() {
  const std::wstring program = L"C:\\Users\\Zo\u00eb\\Camstead\\camstead.exe";
  const auto own = MakeFirewallRule(program, NET_FW_IP_PROTOCOL_TCP, 8443);
  Check(IsOwnFirewallRule(own.Get(), program), "own rule: removed");
  Check(IsOwnFirewallRule(own.Get(),
                          L"c:\\users\\ZO\u00cb\\camstead\\CAMSTEAD.EXE"),
        "own rule, the path in another case: removed");
  Check(!IsOwnFirewallRule(own.Get(), L"D:\\Other\\Camstead\\camstead.exe"),
        "another copy's rule: kept");
  Check(!IsOwnFirewallRule(own.Get(), program + L".old"), "a longer path: kept");
  const auto other = MakeFirewallRule(program, NET_FW_IP_PROTOCOL_UDP, 8555);
  BSTR another = ::SysAllocString(L"Another app");
  if (other != nullptr) other->put_Name(another);
  ::SysFreeString(another);
  Check(!IsOwnFirewallRule(other.Get(), program), "another name: kept");
  Check(!IsOwnFirewallRule(nullptr, program), "no rule: nothing");
}

}  // namespace

int main() {
  TestArguments();
  ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
  TestRule(NET_FW_IP_PROTOCOL_TCP, 8443, L"8443", "TCP rule built");
  TestRule(NET_FW_IP_PROTOCOL_UDP, 8555, L"8555", "UDP rule built");
  TestOwnRules();
  ::CoUninitialize();
  std::printf("%d failed\n", failures);
  return failures == 0 ? 0 : 1;
}
