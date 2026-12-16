#include "firewall_rules.h"

#include <oleauto.h>

using Microsoft::WRL::ComPtr;

const wchar_t* const kFirewallRuleName = L"Camstead hub";
const char* const kAddFirewallRulesArg = "--add-firewall-rules";
const char* const kRemoveFirewallRulesArg = "--remove-firewall-rules";

namespace {

const wchar_t* kRuleGroup = L"Camstead";
const wchar_t* kRuleDescription = L"Phones at home reach the Camstead hub";

// A BSTR for one call.
class Bstr {
 public:
  explicit Bstr(const std::wstring& s)
      : value_(::SysAllocStringLen(s.data(), static_cast<UINT>(s.size()))) {}
  ~Bstr() { ::SysFreeString(value_); }
  Bstr(const Bstr&) = delete;
  Bstr& operator=(const Bstr&) = delete;
  operator BSTR() const { return value_; }

 private:
  BSTR value_;
};

std::optional<int> Port(const std::string& s) {
  if (s.empty() || s.size() > 5) return std::nullopt;
  int value = 0;
  for (char c : s) {
    if (c < '0' || c > '9') return std::nullopt;
    value = value * 10 + (c - '0');
  }
  if (value < 1 || value > 65535) return std::nullopt;
  return value;
}

}  // namespace

std::optional<FirewallPorts> ParseAddFirewallRules(
    const std::vector<std::string>& args) {
  if (args.size() != 3 || args[0] != kAddFirewallRulesArg) return std::nullopt;
  const auto tcp = Port(args[1]);
  const auto udp = Port(args[2]);
  if (!tcp || !udp) return std::nullopt;
  return FirewallPorts{*tcp, *udp};
}

std::wstring AddFirewallRulesParameters(const FirewallPorts& ports) {
  return L"--add-firewall-rules " + std::to_wstring(ports.tcp) + L" " +
         std::to_wstring(ports.udp);
}

ComPtr<INetFwRule> MakeFirewallRule(const std::wstring& program,
                                    NET_FW_IP_PROTOCOL protocol, int port) {
  ComPtr<INetFwRule> rule;
  if (FAILED(::CoCreateInstance(__uuidof(NetFwRule), nullptr,
                                CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&rule)))) {
    return nullptr;
  }
  // The protocol comes before the port: a port needs TCP or UDP.
  const bool ok =
      SUCCEEDED(rule->put_Name(Bstr(kFirewallRuleName))) &&
      SUCCEEDED(rule->put_Description(Bstr(kRuleDescription))) &&
      SUCCEEDED(rule->put_Grouping(Bstr(kRuleGroup))) &&
      SUCCEEDED(rule->put_ApplicationName(Bstr(program))) &&
      SUCCEEDED(rule->put_Protocol(protocol)) &&
      SUCCEEDED(rule->put_LocalPorts(Bstr(std::to_wstring(port)))) &&
      SUCCEEDED(rule->put_Direction(NET_FW_RULE_DIR_IN)) &&
      SUCCEEDED(rule->put_Action(NET_FW_ACTION_ALLOW)) &&
      SUCCEEDED(rule->put_Profiles(NET_FW_PROFILE2_PRIVATE)) &&
      SUCCEEDED(rule->put_Enabled(VARIANT_TRUE));
  return ok ? rule : nullptr;
}

bool IsOwnFirewallRule(INetFwRule* rule, const std::wstring& program) {
  if (rule == nullptr) return false;
  BSTR name = nullptr, app = nullptr;
  const bool read = SUCCEEDED(rule->get_Name(&name)) &&
                    SUCCEEDED(rule->get_ApplicationName(&app)) &&
                    name != nullptr && app != nullptr;
  const bool own =
      read && std::wstring(name) == kFirewallRuleName &&
      ::CompareStringOrdinal(app, -1, program.c_str(),
                             static_cast<int>(program.size()),
                             TRUE) == CSTR_EQUAL;
  ::SysFreeString(name);
  ::SysFreeString(app);
  return own;
}

namespace {

// The firewall's rules, or nullptr.
ComPtr<INetFwRules> PolicyRules() {
  ComPtr<INetFwPolicy2> policy;
  ComPtr<INetFwRules> rules;
  if (FAILED(::CoCreateInstance(__uuidof(NetFwPolicy2), nullptr,
                                CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&policy))) ||
      FAILED(policy->get_Rules(&rules))) {
    return nullptr;
  }
  return rules;
}

// Removes `program`'s rules of this name, and no other copy's: the API
// removes by name, so each of ours gets a name of its own first. 0 when
// none is left.
int RemoveOwnRules(INetFwRules* rules, const std::wstring& program) {
  ComPtr<IUnknown> unknown;
  ComPtr<IEnumVARIANT> items;
  if (FAILED(rules->get__NewEnum(&unknown)) || FAILED(unknown.As(&items))) {
    return 6;
  }
  std::vector<ComPtr<INetFwRule>> own;
  VARIANT item;
  ::VariantInit(&item);
  ULONG fetched = 0;
  while (items->Next(1, &item, &fetched) == S_OK && fetched == 1) {
    ComPtr<INetFwRule> rule;
    if (item.vt == VT_DISPATCH && item.pdispVal != nullptr &&
        SUCCEEDED(item.pdispVal->QueryInterface(IID_PPV_ARGS(&rule))) &&
        IsOwnFirewallRule(rule.Get(), program)) {
      own.push_back(rule);
    }
    ::VariantClear(&item);
  }
  for (size_t i = 0; i < own.size(); i++) {
    const std::wstring unique = std::wstring(kFirewallRuleName) +
                                L" (removed " + std::to_wstring(i) + L")";
    if (FAILED(own[i]->put_Name(Bstr(unique))) ||
        FAILED(rules->Remove(Bstr(unique)))) {
      return 7;
    }
  }
  return 0;
}

}  // namespace

bool ParseRemoveFirewallRules(const std::vector<std::string>& args) {
  return args.size() == 1 && args[0] == kRemoveFirewallRulesArg;
}

int RemoveFirewallRules(const std::wstring& program) {
  const auto rules = PolicyRules();
  if (rules == nullptr) return 2;
  return RemoveOwnRules(rules.Get(), program);
}

int AddFirewallRules(const std::wstring& program, const FirewallPorts& ports) {
  const auto rules = PolicyRules();
  if (rules == nullptr) return 2;
  // This program's earlier rules (other ports, an older copy here) go
  // first; another installed copy's stay.
  if (const int removed = RemoveOwnRules(rules.Get(), program); removed != 0) {
    return removed;
  }
  const auto tcp = MakeFirewallRule(program, NET_FW_IP_PROTOCOL_TCP, ports.tcp);
  const auto udp = MakeFirewallRule(program, NET_FW_IP_PROTOCOL_UDP, ports.udp);
  if (tcp == nullptr || udp == nullptr) return 4;
  if (FAILED(rules->Add(tcp.Get())) || FAILED(rules->Add(udp.Get()))) return 5;
  return 0;
}
