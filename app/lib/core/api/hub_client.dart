import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:camstead/core/api/api_errors.dart';
import 'package:camstead/core/api/cert_pinning.dart';
import 'package:camstead/core/api/download_parts.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:dio/dio.dart';
import 'package:dio/io.dart';

/// Typed HTTPS client for one hub address. Trusts only the pinned
/// certificate ([pinnedHttpClient]) and sends the device token on every
/// request. Every call returns a [Result]; nothing throws for HTTP, TLS or
/// network errors.
class HubClient {
  HubClient({
    required this.address,
    required this.pin,
    String? token,
    Dio? dio,
    Duration receiveTimeout = const Duration(seconds: 15),
  }) : dio =
           dio ??
           pinnedDio(
             baseUrl: address.baseUri.toString(),
             pin: pin,
             token: token,
             receiveTimeout: receiveTimeout,
           );

  final HubAddress address;
  final String pin;
  final Dio dio;

  /// A dio whose connections go through [pinnedHttpClient]; the leaf
  /// certificate is checked again after connecting (defense in depth).
  static Dio pinnedDio({
    required String baseUrl,
    required String pin,
    String? token,
    Duration connectTimeout = const Duration(seconds: 5),
    Duration receiveTimeout = const Duration(seconds: 15),
  }) {
    return Dio(
        BaseOptions(
          baseUrl: baseUrl,
          connectTimeout: connectTimeout,
          receiveTimeout: receiveTimeout,
          sendTimeout: const Duration(seconds: 15),
          contentType: Headers.jsonContentType,
          responseType: ResponseType.json,
          headers: {'Authorization': ?(token == null ? null : 'Bearer $token')},
        ),
      )
      ..httpClientAdapter = IOHttpClientAdapter(
        createHttpClient: () =>
            pinnedHttpClient(pin, connectionTimeout: connectTimeout),
        validateCertificate: (cert, host, port) =>
            cert != null && matchesPin(cert.der, pin),
      );
  }

  Future<Result<T>> _run<T>(
    Future<Response<dynamic>> Function() call,
    T Function(dynamic data) decode,
  ) async {
    try {
      final res = await call();
      try {
        return Ok(decode(res.data));
      } on Object catch (e) {
        // A payload that doesn't match contracts/hub-api.md.
        return Err(
          AppFailure(
            FailureKind.server,
            code: 'bad_response',
            message: e.toString(),
          ),
        );
      }
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    } on Object catch (e) {
      return Err(AppFailure(FailureKind.unknown, message: e.toString()));
    }
  }

  static Json _jsonOrEmpty(Object? d) =>
      d == null || d == '' ? <String, dynamic>{} : asJson(d);

  /// [receiveTimeout] for answers the hub has to wait on (a camera's SD card).
  Future<Result<T>> get<T>(
    String path,
    T Function(Json json) decode, {
    Map<String, dynamic>? query,
    Duration? receiveTimeout,
  }) => _run(
    () => dio.get<dynamic>(
      path,
      queryParameters: query,
      options: receiveTimeout == null
          ? null
          : Options(receiveTimeout: receiveTimeout),
    ),
    (d) => decode(asJson(d)),
  );

  Future<Result<T>> post<T>(
    String path,
    Object? body,
    T Function(Json json) decode, {
    Duration? receiveTimeout,
  }) => _run(
    () => dio.post<dynamic>(
      path,
      data: body,
      options: receiveTimeout == null
          ? null
          : Options(receiveTimeout: receiveTimeout),
    ),
    (d) => decode(_jsonOrEmpty(d)),
  );

  Future<Result<T>> put<T>(
    String path,
    Object? body,
    T Function(Json json) decode, {
    Duration? receiveTimeout,
  }) => _run(
    () => dio.put<dynamic>(
      path,
      data: body,
      options: receiveTimeout == null
          ? null
          : Options(receiveTimeout: receiveTimeout),
    ),
    (d) => decode(_jsonOrEmpty(d)),
  );

  Future<Result<T>> patch<T>(
    String path,
    Object? body,
    T Function(Json json) decode, {
    Duration? receiveTimeout,
  }) => _run(
    () => dio.patch<dynamic>(
      path,
      data: body,
      options: receiveTimeout == null
          ? null
          : Options(receiveTimeout: receiveTimeout),
    ),
    (d) => decode(asJson(d)),
  );

  /// A file as the body (`application/octet-stream`): a firmware upload.
  /// Minutes to send on a slow link; the hub answers once it has it.
  Future<Result<T>> postBytes<T>(
    String path,
    Uint8List body,
    T Function(Json json) decode, {
    Map<String, dynamic>? query,
    Map<String, String> headers = const {},
  }) => _run(
    () => dio.post<dynamic>(
      path,
      data: Stream<List<int>>.value(body),
      queryParameters: query,
      options: Options(
        contentType: 'application/octet-stream',
        headers: {...headers, Headers.contentLengthHeader: body.length},
        sendTimeout: const Duration(minutes: 10),
        receiveTimeout: const Duration(seconds: 60),
      ),
    ),
    (d) => decode(_jsonOrEmpty(d)),
  );

  /// For `204` endpoints.
  Future<Result<void>> send(String method, String path, {Object? body}) => _run(
    () => dio.request<dynamic>(
      path,
      data: body,
      options: Options(method: method),
    ),
    (_) {},
  );

  Future<Result<T>> delete<T>(
    String path,
    T Function(Map<String, dynamic>) decode,
  ) => _run(() => dio.delete<dynamic>(path), (d) => decode(asJson(d)));

  /// JPEG endpoints (`/snapshot`).
  Future<Result<Uint8List>> bytes(String path, {Map<String, dynamic>? query}) =>
      _run(
        () => dio.get<dynamic>(
          path,
          queryParameters: query,
          options: Options(responseType: ResponseType.bytes),
        ),
        (d) => d is Uint8List ? d : Uint8List.fromList((d as List).cast<int>()),
      );

  /// Streams a file (event clips) to [savePath]. A file whose [size] is
  /// known and over [partThreshold] (a long recording, an export) comes in
  /// `Range` parts, which the remote tunnel also carries.
  Future<Result<void>> download(
    String path,
    String savePath, {
    void Function(int received, int total)? onProgress,
    int? size,
  }) {
    if (size != null && size > partThreshold) {
      return _inParts(path, savePath, size, onProgress);
    }
    return _run(
      () => dio.download(
        path,
        savePath,
        onReceiveProgress: onProgress,
        options: Options(receiveTimeout: const Duration(seconds: 90)),
      ),
      (_) {},
    );
  }

  Future<Result<void>> _inParts(
    String path,
    String savePath,
    int size,
    void Function(int received, int total)? onProgress,
  ) async {
    try {
      await downloadInParts(
        file: File(savePath),
        size: size,
        onProgress: onProgress,
        fetch: (range) async {
          final res = await dio.get<List<int>>(
            path,
            options: Options(
              responseType: ResponseType.bytes,
              headers: {'range': range},
              receiveTimeout: const Duration(seconds: 90),
            ),
          );
          return (status: res.statusCode ?? 0, bytes: res.data ?? const []);
        },
      );
      return const Ok(null);
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    } on Object catch (e) {
      return Err(AppFailure(FailureKind.server, message: e.toString()));
    }
  }

  void close() => dio.close(force: true);
}
