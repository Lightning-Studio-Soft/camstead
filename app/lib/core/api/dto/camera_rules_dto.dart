import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// A camera's own rules (ADR 0042, contracts/hub-api.md → "The camera's own
/// rules"): made in its maker's app, listed and switched by the hub. What
/// they do can't be read. Round-trips contracts/fixtures/hub/camera_rules*.json.
class CameraRule extends Equatable {
  const CameraRule({
    required this.id,
    required this.name,
    required this.enabled,
  });

  factory CameraRule.fromJson(Json j) => CameraRule(
    id: asInt(j['id']),
    name: j['name'] as String? ?? '',
    enabled: j['enabled'] as bool? ?? false,
  );

  /// The camera's own number for it.
  final int id;
  final String name;
  final bool enabled;

  CameraRule copyWith({bool? enabled}) =>
      CameraRule(id: id, name: name, enabled: enabled ?? this.enabled);

  Json toJson() => {'id': id, 'name': name, 'enabled': enabled};

  @override
  List<Object?> get props => [id, name, enabled];
}

/// `GET /v1/cameras/{id}/camera-rules`.
class CameraRules extends Equatable {
  const CameraRules({this.rules = const []});

  factory CameraRules.fromJson(Json j) => CameraRules(
    rules: asJsonList(j['rules']).map(CameraRule.fromJson).toList(),
  );

  final List<CameraRule> rules;

  Json toJson() => {'rules': rules.map((r) => r.toJson()).toList()};

  @override
  List<Object?> get props => [rules];
}

/// `PUT /v1/cameras/{id}/camera-rules/{ruleId}`.
class CameraRulePatch extends Equatable {
  const CameraRulePatch({required this.enabled});

  factory CameraRulePatch.fromJson(Json j) =>
      CameraRulePatch(enabled: j['enabled'] as bool);

  final bool enabled;

  Json toJson() => {'enabled': enabled};

  @override
  List<Object?> get props => [enabled];
}
