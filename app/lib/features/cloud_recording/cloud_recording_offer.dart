import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:get_it/get_it.dart';

/// The owner of a hub is offered cloud recording where there is an account
/// to hold it (the demo has its own): as in Camera settings, and for no one
/// else, since plans belong to the owner's account (ADR 0016).
bool cloudRecordingForHub(HubRepository hub) =>
    hub.role == HubRole.owner &&
    (hub.isDemo ||
        (GetIt.I.isRegistered<Env>() && GetIt.I<Env>().accountsEnabled));

/// [camera] can be recorded to the cloud from here: in Phone only, a camera
/// that can't upload itself needs a hub first (ADR 0034), so it isn't
/// offered (Camera settings words that as "needs a hub").
bool cloudRecordingForCamera(HubRepository hub, Camera camera) =>
    cloudRecordingForHub(hub) &&
    (hub.isDemo || !phoneOnlyActive() || camera.capabilities.selfUpload);
