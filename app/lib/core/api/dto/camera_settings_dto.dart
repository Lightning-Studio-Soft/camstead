import 'package:equatable/equatable.dart';

enum CameraSettingKind { toggle, number, choice, text, info }

class CameraSetting extends Equatable {
  const CameraSetting({
    required this.id,
    required this.kind,
    required this.value,
    required this.writable,
    this.options = const [],
    this.min,
    this.max,
    this.maxLength,
  });
  factory CameraSetting.fromJson(Map<String, dynamic> j) => CameraSetting(
    id: j['id'] as String,
    kind: CameraSettingKind.values.byName(j['kind'] as String),
    value: j['value'],
    writable: j['writable'] as bool,
    options: j['options'] as List<dynamic>? ?? const [],
    min: j['min'] as int?,
    max: j['max'] as int?,
    maxLength: j['maxLength'] as int?,
  );
  final String id;
  final CameraSettingKind kind;
  final Object? value;
  final bool writable;
  final List<Object?> options;
  final int? min;
  final int? max;
  final int? maxLength;
  Map<String, dynamic> toJson() => {
    'id': id,
    'kind': kind.name,
    'value': value,
    'writable': writable,
    if (options.isNotEmpty) 'options': options,
    if (min != null) 'min': min,
    if (max != null) 'max': max,
    if (maxLength != null) 'maxLength': maxLength,
  };
  CameraSetting withValue(Object? value) =>
      CameraSetting.fromJson({...toJson(), 'value': value});
  bool accepts(Object? next) =>
      writable &&
      switch (kind) {
        CameraSettingKind.toggle => next is bool,
        CameraSettingKind.number =>
          next is int &&
              min != null &&
              max != null &&
              next >= min! &&
              next <= max!,
        CameraSettingKind.choice => options.contains(next),
        CameraSettingKind.text =>
          next is String &&
              next.runes.length <= (maxLength ?? 128) &&
              !RegExp(r'[\x00-\x1f\x7f]').hasMatch(next),
        CameraSettingKind.info => false,
      };
  @override
  List<Object?> get props => [
    id,
    kind,
    value,
    writable,
    options,
    min,
    max,
    maxLength,
  ];
}

class CameraSettings extends Equatable {
  const CameraSettings({required this.section, required this.fields});
  factory CameraSettings.fromJson(Map<String, dynamic> j) => CameraSettings(
    section: j['section'] as String,
    fields: (j['fields'] as List<dynamic>)
        .map((f) => CameraSetting.fromJson(f as Map<String, dynamic>))
        .toList(),
  );
  final String section;
  final List<CameraSetting> fields;
  Map<String, dynamic> toJson() => {
    'section': section,
    'fields': fields.map((f) => f.toJson()).toList(),
  };
  @override
  List<Object?> get props => [section, fields];
}

class SettingPatch {
  const SettingPatch({
    required this.field,
    required this.value,
    required this.expected,
  });
  factory SettingPatch.fromJson(Map<String, dynamic> j) => SettingPatch(
    field: j['field'] as String,
    value: j['value'],
    expected: j['expected'],
  );
  final String field;
  final Object? value;
  final Object? expected;
  Map<String, dynamic> toJson() => {
    'field': field,
    'value': value,
    'expected': expected,
  };
}
