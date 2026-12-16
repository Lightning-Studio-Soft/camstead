import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:flutter/widgets.dart';
import 'package:get_it/get_it.dart';

/// Builds [builder] against the active hub, and rebuilds it from scratch
/// (new cubits) when the user switches hub or enters/leaves demo mode.
class ActiveHubBuilder extends StatelessWidget {
  const ActiveHubBuilder({required this.builder, super.key});

  final Widget Function(BuildContext context, HubRepository hub) builder;

  @override
  Widget build(BuildContext context) {
    final sessions = GetIt.I<HubSessions>();
    return ListenableBuilder(
      listenable: sessions,
      builder: (context, _) {
        final hub = sessions.active;
        if (hub == null) return const SizedBox.shrink();
        return KeyedSubtree(
          key: ValueKey(sessions.generation),
          child: Builder(builder: (context) => builder(context, hub)),
        );
      },
    );
  }
}
