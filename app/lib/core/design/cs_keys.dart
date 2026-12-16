import 'package:flutter/widgets.dart';

/// A page's own keys (ADR 0108): [bindings] work while the keyboard's focus
/// is on the page, which it takes when it opens. A focused button still
/// gets Enter and Space first.
class CsPageKeys extends StatefulWidget {
  const CsPageKeys({required this.bindings, required this.child, super.key});

  final Map<ShortcutActivator, VoidCallback> bindings;
  final Widget child;

  @override
  State<CsPageKeys> createState() => _CsPageKeysState();
}

class _CsPageKeysState extends State<CsPageKeys> {
  final _focus = FocusNode(debugLabel: 'page keys');

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _focus.requestFocus();
    });
  }

  @override
  void dispose() {
    _focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => CallbackShortcuts(
    bindings: widget.bindings,
    child: Focus(focusNode: _focus, autofocus: true, child: widget.child),
  );
}
