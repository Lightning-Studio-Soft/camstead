import 'package:camstead/core/links/links.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What stays on at home as the hub, step 1 of Set up a hub. Each has its
/// section on mycamstead.com/hub ([anchor]: keep site/hub.html's ids in
/// step).
enum HubChoice {
  /// The Camstead app on a Mac, Windows or Linux computer: Get started.
  computer('computer'),

  /// The Camstead app on an old Android phone: Use as hub.
  androidPhone('android'),

  /// The hub alone on a Raspberry Pi or another Linux box (Docker or the
  /// download).
  linux('linux');

  HubChoice(this.anchor);

  /// The id of its section in site/hub.html.
  final String anchor;

  /// Its section of the hub page, to send to that device.
  Uri get link => SiteLinks.hub.replace(fragment: anchor);
}

/// Step 1's pick. A computer to start with: the most common hub.
class HubChoiceCubit extends Cubit<HubChoice> {
  HubChoiceCubit([super.initialState = HubChoice.computer]);

  void pick(HubChoice choice) => emit(choice);
}
