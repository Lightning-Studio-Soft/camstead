// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for English (`en`).
class AppLocalizationsEn extends AppLocalizations {
  AppLocalizationsEn([String locale = 'en']) : super(locale);

  @override
  String get accountTitle => 'Account';

  @override
  String get accountSignIn => 'Sign in';

  @override
  String get accountHeadline => 'Your Camstead account';

  @override
  String get accountHelper => 'Optional. You don\'t need one at home.';

  @override
  String get accountContinueApple => 'Continue with Apple';

  @override
  String get accountContinueGoogle => 'Continue with Google';

  @override
  String get accountBrowserWaitTitle => 'Finish in your browser';

  @override
  String get accountBrowserWaitGoogle => 'Sign in with Google there.';

  @override
  String get accountBrowserWaitApple => 'Sign in with Apple there.';

  @override
  String get accountBrowserFailed => 'Couldn\'t open your browser.';

  @override
  String get accountContinueEmail => 'Continue with email';

  @override
  String get accountEmailTitle => 'Sign in with email';

  @override
  String get accountEmailLabel => 'Email';

  @override
  String get accountEmailHint => 'you@example.com';

  @override
  String get accountSendCode => 'Send code';

  @override
  String get accountCodeTitle => 'Check your email';

  @override
  String accountCodeSent(String email) {
    return 'We sent a code to $email.';
  }

  @override
  String get accountCodeLabel => '6-digit code';

  @override
  String get accountVerify => 'Sign in';

  @override
  String get accountResend => 'Resend code';

  @override
  String get accountChangeEmail => 'Change email';

  @override
  String get accountInvalidEmail => 'Check the email address.';

  @override
  String get accountInvalidCode => 'That code didn\'t work.';

  @override
  String get accountSignInFailed => 'Couldn\'t sign in. Try again.';

  @override
  String get accountSignedIn => 'Signed in';

  @override
  String accountSignedInWith(String provider) {
    return 'Signed in with $provider';
  }

  @override
  String get accountProviderApple => 'Apple';

  @override
  String get accountProviderGoogle => 'Google';

  @override
  String get accountProviderEmail => 'email';

  @override
  String get accountDevices => 'Signed-in devices';

  @override
  String get accountDevicesFailed => 'Couldn\'t load your devices.';

  @override
  String get accountDeviceUnknown => 'Device';

  @override
  String accountLastUsed(String when) {
    return 'Active $when';
  }

  @override
  String get accountSignOut => 'Sign out';

  @override
  String get accountSignedOut => 'Signed out';

  @override
  String get accountDeviceSignedOut => 'Device signed out';

  @override
  String get accountDelete => 'Delete account';

  @override
  String get accountDeleteTitle => 'Delete your account?';

  @override
  String get accountDeleteHelper =>
      'This can\'t be undone. Hubs and cameras stay.';

  @override
  String get accountDeleteRenews =>
      'Cancel your plan first. Deleting doesn\'t stop it.';

  @override
  String get accountDeleteConfirm => 'Delete';

  @override
  String get accountDeleted => 'Account deleted';

  @override
  String get accountDeleteFootnote => 'Your hubs, cameras and clips stay.';

  @override
  String get accountSessionEnded => 'Signed out of your account';

  @override
  String get accountOffline => 'Can\'t reach Camstead right now';

  @override
  String get adminOwnerOnly => 'Only the owner changes these';

  @override
  String get adminUnsupported => 'Not on this camera';

  @override
  String get adminUsersTitle => 'Users';

  @override
  String get adminUsersHint => 'Who can sign in to the camera';

  @override
  String get adminTimeTitle => 'Time';

  @override
  String get adminTimeHint => 'Time zone and clock';

  @override
  String get adminFirmwareTitle => 'Firmware';

  @override
  String get adminFirmwareHint => 'Version and updates';

  @override
  String get adminNetworkTitle => 'Network';

  @override
  String get adminNetworkHint => 'Address, DNS and ports';

  @override
  String get adminRestartTitle => 'Restart and reset';

  @override
  String get adminRestartHint => 'Restart now or factory reset';

  @override
  String get adminSecureTitle => 'Secure this camera';

  @override
  String get adminSecureWhy => 'No password: open to your Wi-Fi';

  @override
  String get adminSecurePhoneNote =>
      'Deleting the app means resetting the camera';

  @override
  String get adminSecureAction => 'Secure';

  @override
  String get adminSecureDone => 'Camera secured';

  @override
  String get adminSecuredNote => 'Only your hub knows its password';

  @override
  String get adminSecuredNotePhone => 'Only this phone knows its password';

  @override
  String get adminSecureFailed => 'Couldn\'t set a new password';

  @override
  String get adminLevelAdmin => 'Admin';

  @override
  String get adminLevelGuest => 'Guest';

  @override
  String get adminHubLogin => 'The hub signs in with it';

  @override
  String get adminHubLoginPhone => 'This phone signs in with it';

  @override
  String get adminOnlyAdmin => 'The camera needs an admin';

  @override
  String get adminAddUser => 'Add user';

  @override
  String get adminAddUserTitle => 'New camera user';

  @override
  String get adminUserName => 'Name';

  @override
  String get adminPassword => 'Password';

  @override
  String get adminAddAction => 'Add';

  @override
  String get adminUserAdded => 'User added';

  @override
  String get adminNewPassword => 'New password';

  @override
  String adminPasswordTitle(String name) {
    return 'Password for $name';
  }

  @override
  String get adminPasswordSaved => 'Password changed';

  @override
  String get adminDeleteUser => 'Delete';

  @override
  String adminDeleteUserTitle(String name) {
    return 'Delete $name?';
  }

  @override
  String get adminDeleteUserHelper =>
      'They can\'t sign in to the camera any more';

  @override
  String get adminUserDeleted => 'User deleted';

  @override
  String get adminPasswordsHidden => 'Passwords are never shown again';

  @override
  String get adminNameProblem => 'Letters, digits, . _ or -, not in use';

  @override
  String adminPasswordProblem(int min, int max) {
    return '$min to $max characters, no spaces';
  }

  @override
  String get adminClock => 'Camera clock';

  @override
  String get adminClockRight => 'On time';

  @override
  String adminClockFast(String n) {
    return '$n fast';
  }

  @override
  String adminClockSlow(String n) {
    return '$n slow';
  }

  @override
  String get adminSyncClock => 'Sync clock';

  @override
  String get adminClockSynced => 'Clock synced';

  @override
  String get adminTimeZone => 'Time zone';

  @override
  String get adminZoneTitle => 'Camera time zone';

  @override
  String get adminZoneThisPhone => 'This device\'s';

  @override
  String adminZoneThisPhoneHint(String zone) {
    return '$zone, summer time included';
  }

  @override
  String get adminZoneOffsets => 'Or a fixed offset';

  @override
  String get adminSummerTime => 'Summer time';

  @override
  String adminSummerTimeRule(String start, String end) {
    return '$start to $end';
  }

  @override
  String adminRuleWeek(String n) {
    String _temp0 = intl.Intl.selectLogic(n, {
      '1': '1st',
      '2': '2nd',
      '3': '3rd',
      '4': '4th',
      'other': 'last',
    });
    return '$_temp0';
  }

  @override
  String get adminDisplay => 'On the picture';

  @override
  String get adminHourFormat => 'Hours';

  @override
  String get adminHours24 => '24 h';

  @override
  String get adminHours12 => '12 h';

  @override
  String get adminDateOrder => 'Date';

  @override
  String get adminTimeServer => 'Time server';

  @override
  String get adminTimeSaved => 'Time saved';

  @override
  String get adminTimeChanged => 'Changed elsewhere. Showing the latest';

  @override
  String get adminVersion => 'Version';

  @override
  String get adminBuild => 'Built';

  @override
  String get adminHardware => 'Hardware';

  @override
  String get adminCheckOnline => 'Check online';

  @override
  String get adminCheckWhy => 'Asks Reolink\'s servers once';

  @override
  String get adminCheckedLatest => 'Up to date';

  @override
  String get adminCheckedAvailable => 'Update available';

  @override
  String adminCheckedVersion(String version) {
    return '$version available';
  }

  @override
  String get adminCheckedUnknown => 'Reolink didn\'t answer';

  @override
  String get adminInstallFile => 'Install a file';

  @override
  String get adminInstallFileHint => 'From reolink.com, for this model';

  @override
  String get adminChooseFile => 'Choose file';

  @override
  String get adminInstallTitle => 'Install this firmware?';

  @override
  String get adminInstallWarning =>
      'Keep it powered. A wrong file can break it';

  @override
  String get adminInstallAction => 'Install';

  @override
  String get adminInstallSending => 'Sending the file';

  @override
  String get adminInstallInstalling => 'Installing';

  @override
  String get adminInstallFailed => 'Not installed';

  @override
  String get adminInstallRestarts => 'It restarts by itself when done';

  @override
  String get adminInstallBadFile => 'Not a firmware file for this camera';

  @override
  String get adminInstallAtHome => 'Install it on the home network';

  @override
  String get adminRestartNow => 'Restart now';

  @override
  String get adminRestartNowHint => 'Offline for about a minute';

  @override
  String get adminRestartConfirm => 'Restart the camera?';

  @override
  String get adminRestartAction => 'Restart';

  @override
  String get adminRestarting => 'Restarting';

  @override
  String get adminScheduledRestart => 'Scheduled restart';

  @override
  String get adminFactoryReset => 'Factory reset';

  @override
  String get adminFactoryResetHint => 'Erases its settings, users and password';

  @override
  String get adminResetConfirm1 => 'Reset to factory settings?';

  @override
  String get adminResetConfirm1Helper => 'Everything on the camera is erased';

  @override
  String get adminResetContinue => 'Continue';

  @override
  String get adminResetConfirm2 => 'Remove it from the hub?';

  @override
  String get adminResetConfirm2Phone => 'Remove it from this phone?';

  @override
  String get adminResetConfirm2Helper => 'Its clips and history go too';

  @override
  String get adminResetAction => 'Reset';

  @override
  String get adminResetDone => 'Camera reset';

  @override
  String get adminAddressType => 'Address';

  @override
  String get adminDhcp => 'From the router';

  @override
  String get adminStatic => 'Fixed';

  @override
  String get adminIpAddress => 'IP address';

  @override
  String get adminMask => 'Mask';

  @override
  String get adminGateway => 'Gateway';

  @override
  String get adminAddressTitle => 'Camera address';

  @override
  String get adminAddressProblem => 'Check the address, mask and gateway';

  @override
  String get adminMoveConfirm => 'Move the camera?';

  @override
  String get adminMoveHelper => 'Camstead follows it to the new address';

  @override
  String get adminMoveAction => 'Move';

  @override
  String get adminDnsAuto => 'DNS from the router';

  @override
  String get adminDnsPrimary => 'DNS server';

  @override
  String get adminDnsSecondary => 'Second DNS';

  @override
  String get adminDnsProblem => 'Not an IPv4 address';

  @override
  String get adminServices => 'Services';

  @override
  String adminPort(int port) {
    return 'Port $port';
  }

  @override
  String adminPortTitle(String service) {
    return '$service port';
  }

  @override
  String get adminPortProblem => '1 to 65535, not used by another service';

  @override
  String get adminNeeded => 'Camstead needs it';

  @override
  String get adminAlwaysOn => 'Always on';

  @override
  String get adminRemoteAccess => 'Outside access';

  @override
  String get adminUpnp => 'UPnP';

  @override
  String get adminUpnpHint => 'Opens router ports. Turns off only';

  @override
  String get adminOn => 'On';

  @override
  String get adminOff => 'Off';

  @override
  String get adminNetworkSaved => 'Network saved';

  @override
  String get adminFollowing => 'Following the camera';

  @override
  String adminMoved(String address) {
    return 'Now at $address';
  }

  @override
  String get adminLost => 'Camera not found';

  @override
  String get adminFindIt => 'Find it';

  @override
  String adminMac(String mac) {
    return 'MAC $mac';
  }

  @override
  String get adminNotHubNetwork => 'The hub isn\'t on that network';

  @override
  String get adminNotHubNetworkPhone => 'This phone isn\'t on that network';

  @override
  String get adminAddressInUse => 'That address is taken';

  @override
  String get adminCantFollow => 'Couldn\'t find it at that address';

  @override
  String get alertsTitle => 'Alerts';

  @override
  String alertsCameraTitle(String camera) {
    return '$camera alerts';
  }

  @override
  String get alertsHome => 'Home';

  @override
  String get alertsAway => 'Away';

  @override
  String get alertsNow => 'Now';

  @override
  String get alertsAbout => 'Alert me about';

  @override
  String get alertsKindRings => 'Rings';

  @override
  String get alertsKindCars => 'Cars';

  @override
  String get alertsKindSounds => 'Loud sounds';

  @override
  String get alertsKindMotion => 'Any motion';

  @override
  String get alertsNothing => 'No alerts';

  @override
  String get alertsReadyAll => 'Every camera alerts you';

  @override
  String alertsReadyOnly(String camera) {
    return 'Only $camera alerts you';
  }

  @override
  String alertsReadyOne(String camera) {
    return '$camera alerts you';
  }

  @override
  String alertsReadySome(int count, int total) {
    return '$count of $total cameras alert you';
  }

  @override
  String get alertsReadyNone => 'No camera alerts you';

  @override
  String get alertsReadyHome => 'Right now, in Home mode';

  @override
  String get alertsReadyAway => 'Right now, in Away mode';

  @override
  String alertsQuietNow(String time) {
    return 'Quiet until $time';
  }

  @override
  String get alertsQuietRings => 'Rings come without a sound';

  @override
  String get alertsQuietNone => 'No alerts until then';

  @override
  String get alertsSnooze => 'Snooze';

  @override
  String get alertsSnoozeRings => 'Rings still come';

  @override
  String get alertsSnoozeHelper => 'No alerts from this camera';

  @override
  String get alertsSnoozeHalfHour => '30 min';

  @override
  String get alertsSnoozeHour => '1 hour';

  @override
  String get alertsSnoozeFourHours => '4 hours';

  @override
  String get alertsSnoozeMorning => 'Until morning';

  @override
  String alertsSnoozedUntil(String time) {
    return 'Snoozed until $time';
  }

  @override
  String get alertsSnoozeEnd => 'End';

  @override
  String get alertsUseOnAll => 'Use on all cameras';

  @override
  String get alertsUseOnAllTitle => 'Use on all cameras?';

  @override
  String alertsUseOnAllHelper(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Replaces the ticks on $count cameras',
      one: 'Replaces the ticks on 1 camera',
    );
    return '$_temp0';
  }

  @override
  String get alertsUseOnAllConfirm => 'Use';

  @override
  String alertsUsedOnAll(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Used on $count cameras',
      one: 'Used on 1 camera',
    );
    return '$_temp0';
  }

  @override
  String get alertsOldHub => 'Update your hub to pick each kind at Home';

  @override
  String get alertsPhoneOnly => 'Alerts come while the home is set to Away';

  @override
  String get alertsNoCameras => 'Add a camera to get alerts';

  @override
  String get alertsNothingToPick => 'This camera has no alerts';

  @override
  String get alertsThisPhone => 'On this phone';

  @override
  String get alertsThisComputer => 'On this computer';

  @override
  String get alertsPictures => 'Pictures in alerts';

  @override
  String get alertsPicturesHelper => 'Private, gone after an hour';

  @override
  String get alertsOpen => 'Alert settings';

  @override
  String get alertsActionSnooze => 'Snooze 1 hour';

  @override
  String get alertsActionFailed => 'Couldn\'t snooze';

  @override
  String get alertsActionFailedHelper => 'Tap to try in Camstead';

  @override
  String alertsModeOnly(String name) {
    return '$name only';
  }

  @override
  String alertsModeSome(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras',
      one: '1 camera',
    );
    return '$_temp0';
  }

  @override
  String get alertsModeAll => 'All cameras';

  @override
  String get automationsTitle => 'Automations';

  @override
  String get automationsSettingsHint => 'When this happens, do that';

  @override
  String get automationsPhoneNote => 'Runs only while Camstead is open';

  @override
  String get automationsEmpty => 'No automations yet';

  @override
  String get automationsEmptyHelper => 'Lights, alerts and more, on their own';

  @override
  String get automationsAdd => 'Add';

  @override
  String get automationsTemplatesTitle => 'Start from';

  @override
  String get automationsTemplatePersonNight => 'Person at night';

  @override
  String get automationsTemplatePersonNightHint => 'Light on and an alert';

  @override
  String get automationsTemplateLeft => 'Everyone left';

  @override
  String get automationsTemplateLeftHint => 'Privacy off on every camera';

  @override
  String get automationsTemplateHome => 'Someone home';

  @override
  String get automationsTemplateHomeHint => 'Every camera goes private';

  @override
  String get automationsTemplateDoorbell => 'Doorbell';

  @override
  String get automationsTemplateDoorbellHint => 'Record a clip and alert';

  @override
  String get automationsTemplateBlank => 'Blank';

  @override
  String get automationsTemplateBlankHint => 'Build it step by step';

  @override
  String automationsRanAt(String time) {
    return 'Ran $time';
  }

  @override
  String automationsFailedAt(String time) {
    return 'Failed $time';
  }

  @override
  String get automationsNeverRan => 'Never ran';

  @override
  String get automationsAnyCamera => 'Any camera';

  @override
  String get automationsWhenAway => 'Everyone left';

  @override
  String get automationsWhenHome => 'Someone home';

  @override
  String get automationsDoorbell => 'Doorbell';

  @override
  String get automationsNewTitle => 'New automation';

  @override
  String get automationsEditTitle => 'Edit automation';

  @override
  String get automationsName => 'Name';

  @override
  String get automationsWhen => 'When';

  @override
  String get automationsIf => 'If';

  @override
  String get automationsThen => 'Then';

  @override
  String get automationsTriggerDetection => 'Detection';

  @override
  String get automationsTriggerMode => 'Home or Away';

  @override
  String get automationsAnyMode => 'Any mode';

  @override
  String get automationsOnlyHours => 'Only at set hours';

  @override
  String get automationsOnlyHoursHint => 'In this device\'s time zone';

  @override
  String get automationsCooldown => 'Rest between runs';

  @override
  String get automationsCooldownHint => 'It won\'t run again sooner';

  @override
  String get automationsAddStep => 'Add step';

  @override
  String get automationsStepsTitle => 'Add a step';

  @override
  String get automationsActionPush => 'Alert';

  @override
  String get automationsActionPushHint =>
      'Follows each device\'s alert settings';

  @override
  String get automationsActionEmail => 'Email';

  @override
  String get automationsActionEmailHint => 'The hub\'s mail, with the picture';

  @override
  String get automationsActionEmailOff => 'Set up Settings → Email first';

  @override
  String get automationsActionRecord => 'Record clip';

  @override
  String get automationsActionRecordHint => 'From a few seconds before';

  @override
  String get automationsActionLight => 'Light on';

  @override
  String get automationsActionLightHint => 'Then off again';

  @override
  String get automationsActionPreset => 'Go to preset';

  @override
  String get automationsActionPresetHint => 'Turn the camera';

  @override
  String get automationsActionPrivacyOn => 'Privacy on';

  @override
  String get automationsActionPrivacyOff => 'Privacy off';

  @override
  String get automationsActionPrivacyHint => 'Hide or wake cameras';

  @override
  String get automationsActionPrivacyOnHint => 'No video or events';

  @override
  String get automationsActionPrivacyOffHint => 'Cameras watch again';

  @override
  String get automationsActionMode => 'Switch mode';

  @override
  String get automationsActionModeHint => 'Home or Away';

  @override
  String get automationsActionWebhook => 'Webhook';

  @override
  String get automationsActionWebhookHint => 'Post to an address';

  @override
  String get automationsActionMqtt => 'MQTT';

  @override
  String get automationsActionMqttHint => 'Publish on the MQTT bridge';

  @override
  String get automationsActionMqttOff => 'The hub has no MQTT bridge';

  @override
  String get automationsActionSiren => 'Siren';

  @override
  String get automationsActionSirenHint => 'Loud. Tests never sound it';

  @override
  String get automationsLoud => 'Loud';

  @override
  String get automationsActionOther => 'Other step';

  @override
  String get automationsCameraTrigger => 'The camera that saw it';

  @override
  String get automationsCameraAll => 'Every camera';

  @override
  String get automationsCamera => 'Camera';

  @override
  String get automationsFor => 'For';

  @override
  String get automationsDelay => 'Wait first';

  @override
  String get automationsNoDelay => 'At once';

  @override
  String automationsAfter(String time) {
    return 'After $time';
  }

  @override
  String automationsSeconds(int count) {
    return '$count s';
  }

  @override
  String automationsMinutes(int count) {
    return '$count min';
  }

  @override
  String get automationsPreset => 'Preset';

  @override
  String automationsPresetNumber(int number) {
    return 'Preset $number';
  }

  @override
  String get automationsWebhookUrl => 'Address';

  @override
  String get automationsWebhookHeader => 'Header';

  @override
  String get automationsWebhookSecret => 'Secret';

  @override
  String get automationsWebhookSecretSaved => 'Saved';

  @override
  String get automationsWebhookSecretNone => 'None';

  @override
  String get automationsWebhookSecretHint => 'Sent in the header, never shown';

  @override
  String get automationsDone => 'Done';

  @override
  String get automationsRemoveStep => 'Remove';

  @override
  String get automationsSave => 'Save';

  @override
  String get automationsTest => 'Test';

  @override
  String get automationsDelete => 'Delete';

  @override
  String get automationsDeleteConfirm => 'Delete automation?';

  @override
  String get automationsDeleteHelper => 'It stops at once';

  @override
  String get automationsSaved => 'Saved';

  @override
  String get automationsTestTitle => 'Test results';

  @override
  String get automationsOutcomeOk => 'Done';

  @override
  String get automationsOutcomeSkipped => 'Skipped';

  @override
  String get automationsOutcomeFailed => 'Failed';

  @override
  String get automationsReasonCameraOffline => 'Camera offline';

  @override
  String get automationsReasonUnsupported => 'The camera can\'t';

  @override
  String get automationsReasonPrivacy => 'Privacy mode is on';

  @override
  String get automationsReasonNotSetUp => 'Email isn\'t set up';

  @override
  String get automationsReasonMqttOff => 'MQTT is off';

  @override
  String get automationsReasonNeedsHub => 'Needs a hub at home';

  @override
  String get automationsReasonAlreadySent => 'Alerted already';

  @override
  String get automationsReasonTest => 'Never in a test';

  @override
  String get automationsReasonNobody => 'No device took it';

  @override
  String get automationsReasonRate => 'Too many at once';

  @override
  String get automationsReasonRefused => 'The server refused';

  @override
  String get automationsReasonTimeout => 'No answer';

  @override
  String get automationsReasonDiskFull => 'The disk is full';

  @override
  String get automationsReasonUnchanged => 'Nothing to change';

  @override
  String get automationsReasonFailed => 'Didn\'t work';

  @override
  String get automationsNeedName => 'Give it a name';

  @override
  String get automationsNeedStep => 'Add a step';

  @override
  String get automationsNeedDetection => 'Pick a detection';

  @override
  String get automationsNoticeTitle => 'Automation';

  @override
  String automationsActivityChanged(String name) {
    return 'Changed $name';
  }

  @override
  String automationsActivityRan(String name) {
    return 'Ran $name';
  }

  @override
  String automationsActivityFailed(String name) {
    return '$name failed';
  }

  @override
  String get brandPresetsTitle => 'Which brand?';

  @override
  String get brandPresetsHelper => 'Or paste its video link';

  @override
  String get brandPresetsSearch => 'Search brands';

  @override
  String get brandPresetsNone => 'No brand by that name';

  @override
  String get brandPresetsUnavailable => 'Brands need a newer hub';

  @override
  String get brandPresetsFailed => 'Brands didn\'t load';

  @override
  String get brandPresetsGenericOnvif => 'ONVIF camera';

  @override
  String get brandPresetsGenericOnvifLine => 'Any brand, by its address';

  @override
  String get brandPresetsGenericRtsp => 'RTSP camera';

  @override
  String get brandPresetsGenericRtspLine => 'Any brand, by its video link';

  @override
  String get brandPresetsPaste => 'Paste link';

  @override
  String get brandPresetsOtherHelper => 'Pick its brand, or paste a link';

  @override
  String get brandPresetsLineTitle => 'Which kind?';

  @override
  String get brandPresetsPopular => 'Popular';

  @override
  String get brandPresetsAllBrands => 'A to Z';

  @override
  String get brandPresetsReadyTitle => 'Get it ready';

  @override
  String get brandPresetsReadyGuide => 'Open guide';

  @override
  String get brandPresetsReadyDone => 'It\'s ready';

  @override
  String get brandPresetsReadyContinue => 'Continue';

  @override
  String brandPresetsReadyStep(int number) {
    return 'Step $number';
  }

  @override
  String get brandPresetsGuideFailed => 'Couldn\'t open the page';

  @override
  String get brandPresetsFirst => 'Before you start';

  @override
  String get brandPresetsAddress => 'Address';

  @override
  String get brandPresetsAddressInvalid => 'An address like 192.168.1.50';

  @override
  String get brandPresetsChannel => 'Channel';

  @override
  String brandPresetsChannelHelper(int first, int max) {
    return 'From $first to $max';
  }

  @override
  String get brandPresetsChannelInvalid => 'Not a channel it has';

  @override
  String brandPresetsLockout(int tries, int minutes) {
    return '$tries wrong tries lock it for $minutes min';
  }

  @override
  String get brandPresetsLink => 'Its video link';

  @override
  String get brandPresetsLoginMoved => 'Login moved to its own fields';

  @override
  String get brandPresetsConsole => 'Console address';

  @override
  String get brandPresetsApiKey => 'API key';

  @override
  String get brandPresetsApiKeyMissing => 'Paste the key from UniFi';

  @override
  String get brandPresetsApiKeyRefused => 'The console refused this key';

  @override
  String get brandPresetsCloudPassword => 'TP-Link password';

  @override
  String get brandPresetsCloudPasswordHelper =>
      'TP-Link ID password, the camera checks it at home';

  @override
  String get brandPresetsCloudPasswordMissing => 'Enter your TP-Link password';

  @override
  String get brandPresetsCloudPasswordRefused =>
      'The camera refused this password';

  @override
  String get brandPresetsNoStream => 'No video at its address';

  @override
  String get bridgesServer => 'Server address';

  @override
  String get bridgesToken => 'Access token';

  @override
  String get bridgesTokenMissing => 'Paste a token';

  @override
  String get bridgesTokenRefused => 'Token refused';

  @override
  String get bridgesServerUser => 'Server user';

  @override
  String get bridgesTpLinkEmail => 'TP-Link email';

  @override
  String get bridgesDoorbirdUser => 'DoorBird user';

  @override
  String get cameraCertificateChanged => 'Certificate changed';

  @override
  String cameraCertificateBanner(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Certificates changed',
      one: 'Certificate changed',
    );
    return '$_temp0';
  }

  @override
  String get cameraCertificateBannerHelper => 'Tap to check the new one';

  @override
  String get cameraCertificateTrustTitle => 'Camera changed. Trust it?';

  @override
  String cameraCertificateTrustHelper(String camera) {
    return '$camera: only if you reset or replaced it';
  }

  @override
  String get cameraCertificateTrust => 'Trust';

  @override
  String get cameraCertificateTrusted => 'Certificate trusted';

  @override
  String cameraPasswordsNeeded(num count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Passwords needed',
      one: 'Password needed',
    );
    return '$_temp0';
  }

  @override
  String cameraPasswordsNeededHelper(num count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Tap to enter them again',
      one: 'Tap to enter it again',
    );
    return '$_temp0';
  }

  @override
  String get cameraPasswordsTitle => 'Camera passwords';

  @override
  String get cameraPasswordsHelper => 'Each camera\'s own password';

  @override
  String get cameraPasswordsSaved => 'Saved';

  @override
  String get cameraRulesTitle => 'Camera\'s own rules';

  @override
  String get cameraRulesHint => 'Made in its maker\'s app';

  @override
  String get cameraRulesNotice =>
      'Switch them here. Edit them in the camera\'s app';

  @override
  String get cameraRulesReadOnly => 'Only the owner switches them';

  @override
  String get cameraRulesEmpty => 'No rules on this camera';

  @override
  String get cameraRulesEmptyHelper => 'Make them in its maker\'s app';

  @override
  String get cameraRulesOn => 'Rule on';

  @override
  String get cameraRulesOff => 'Rule off';

  @override
  String get cameraRulesSaving => 'Saving…';

  @override
  String get cameraWifiTitle => 'Wi-Fi';

  @override
  String get cameraWifiHint => 'Network and signal';

  @override
  String get cameraWifiNetwork => 'Network';

  @override
  String get cameraWifiSignal => 'Signal';

  @override
  String get cameraWifiBars4 => 'Excellent';

  @override
  String get cameraWifiBars3 => 'Good';

  @override
  String get cameraWifiBars2 => 'Fair';

  @override
  String get cameraWifiBars1 => 'Weak';

  @override
  String get cameraWifiBars0 => 'No signal';

  @override
  String cameraWifiBarsLabel(int bars) {
    return '$bars of 4 bars';
  }

  @override
  String cameraWifiDbm(int dbm) {
    return '$dbm dBm';
  }

  @override
  String get cameraWifiBand => 'Band';

  @override
  String get cameraWifiBand24 => '2.4 GHz';

  @override
  String get cameraWifiBand5 => '5 GHz';

  @override
  String get cameraWifiLink => 'Connected by';

  @override
  String get cameraWifiLinkWifi => 'Wi-Fi';

  @override
  String get cameraWifiLinkCable => 'Cable';

  @override
  String get cameraWifiCableNote => 'It uses its cable while plugged in';

  @override
  String get cameraWifiChange => 'Change network';

  @override
  String get cameraWifiPickTitle => 'Choose a network';

  @override
  String get cameraWifiScanning => 'Looking for networks';

  @override
  String get cameraWifiScanFailed => 'Couldn\'t list networks';

  @override
  String get cameraWifiOther => 'Other network';

  @override
  String get cameraWifiOtherHint => 'Type its name';

  @override
  String get cameraWifiOpen => 'Open';

  @override
  String get cameraWifiCurrent => 'In use';

  @override
  String get cameraWifiPickFootnote => 'Pick a network your hub is on';

  @override
  String get cameraWifiPickFootnotePhone => 'Pick a network this phone is on';

  @override
  String get cameraWifiJoinTitle => 'Join a network';

  @override
  String get cameraWifiName => 'Network name';

  @override
  String get cameraWifiPassword => 'Password';

  @override
  String get cameraWifiPasswordOpen => 'Empty if it\'s open';

  @override
  String get cameraWifiShowPassword => 'Show password';

  @override
  String get cameraWifiHidePassword => 'Hide password';

  @override
  String get cameraWifiNameProblem => 'Up to 32 characters';

  @override
  String get cameraWifiPasswordProblem => '8 to 63 characters';

  @override
  String get cameraWifiJoin => 'Join';

  @override
  String get cameraWifiConfirmTitle => 'Switch network?';

  @override
  String get cameraWifiConfirmHelper => 'The camera goes offline for a moment';

  @override
  String get cameraWifiConfirmAction => 'Switch';

  @override
  String cameraWifiTrying(String ssid) {
    return 'Trying $ssid';
  }

  @override
  String get cameraWifiTryingHelper => 'This can take a minute';

  @override
  String cameraWifiSwitching(String ssid) {
    return 'Joining $ssid';
  }

  @override
  String get cameraWifiSwitchingHelper => 'Back online in a minute';

  @override
  String cameraWifiJoined(String ssid) {
    return 'On $ssid now';
  }

  @override
  String cameraWifiJoinedHelper(String address) {
    return 'Found at $address';
  }

  @override
  String cameraWifiStayed(String ssid) {
    return 'Still on $ssid';
  }

  @override
  String get cameraWifiStayedHelper => 'It didn\'t take the new network';

  @override
  String get cameraWifiSaved => 'Saved for later';

  @override
  String get cameraWifiSavedHelper => 'It stays on its cable';

  @override
  String get cameraWifiLost => 'Camera not found';

  @override
  String cameraWifiLostHelper(String ssid) {
    return 'Is your hub on $ssid?';
  }

  @override
  String cameraWifiLostHelperPhone(String ssid) {
    return 'Is this phone on $ssid?';
  }

  @override
  String get cameraWifiTestFailed => 'It couldn\'t join that network';

  @override
  String get cameraWifiCantFollow => 'The hub couldn\'t follow it';

  @override
  String get cameraWifiCantFollowPhone => 'This phone couldn\'t follow it';

  @override
  String get camerasPasswordHelperPhone => 'It stays on this phone';

  @override
  String get camerasSettings => 'Camera settings';

  @override
  String get camerasEditGroup => 'Edit';

  @override
  String camerasGroupsOf(String name) {
    return 'Groups for $name';
  }

  @override
  String get camerasGroupsHelper => 'Cameras in a shared group are shared too';

  @override
  String get camerasNoGroups => 'None';

  @override
  String camerasGroupCount(int count) {
    return '$count groups';
  }

  @override
  String get camerasOnTheCamera => 'On the camera';

  @override
  String get camerasOnTheCameraHint => 'Lights, storage, network and more';

  @override
  String get camerasRecordingSection => 'Recording';

  @override
  String get camerasDetectionSection => 'Detection and privacy';

  @override
  String get camerasControlsSection => 'Controls';

  @override
  String get camerasAdvancedSection => 'Advanced';

  @override
  String get camerasSomeMissing => 'Some settings aren\'t on this camera';

  @override
  String get camerasManagersOnly => 'Only owners and admins change these';

  @override
  String get camerasRemoveCamera => 'Remove camera';

  @override
  String get camerasRemoveHelper => 'Its clips and history go too';

  @override
  String get camerasAdd => 'Add camera';

  @override
  String get camerasEmptyTitle => 'No cameras yet';

  @override
  String get camerasEmptyOwner => 'Add one from your network';

  @override
  String get camerasEmptyMember => 'Ask the owner to add one';

  @override
  String get camerasEmptyLooking => 'Looking on your network';

  @override
  String get camerasEmptyFound => 'Found on your network';

  @override
  String get camerasFailedHelper => 'Check you\'re on your home Wi-Fi';

  @override
  String get camerasOffline => 'Offline';

  @override
  String get camerasConnecting => 'Connecting';

  @override
  String get camerasAuthFailed => 'Password changed';

  @override
  String get camerasPrivacy => 'Privacy on';

  @override
  String get camerasQuiet => 'All quiet';

  @override
  String get camerasSwitchHub => 'Switch home';

  @override
  String get camerasAddTitle => 'Add a camera';

  @override
  String get camerasSearching => 'Looking for cameras';

  @override
  String get camerasFound => 'On your network';

  @override
  String get camerasScanAgain => 'Scan again';

  @override
  String get camerasNoneFound => 'No new cameras found';

  @override
  String get camerasUnknown => 'Camera';

  @override
  String get camerasAlreadyAdded => 'Added';

  @override
  String get camerasManual => 'Or type its address';

  @override
  String get camerasAddressHint => '192.168.1.50';

  @override
  String get camerasAddressInvalid => 'That\'s not an address';

  @override
  String get camerasContinue => 'Continue';

  @override
  String get camerasPasswordTitle => 'Camera password';

  @override
  String get camerasPasswordHelper => 'It stays on your hub';

  @override
  String get camerasUsername => 'Username';

  @override
  String get camerasPassword => 'Password';

  @override
  String get camerasPasswordResetHint => 'Blank on a reset camera';

  @override
  String get camerasShowPassword => 'Show password';

  @override
  String get camerasHidePassword => 'Hide password';

  @override
  String get camerasNameOptional => 'Optional name';

  @override
  String camerasAdding(String host) {
    return 'Adding $host';
  }

  @override
  String get camerasAddingHelper => 'This takes a few seconds';

  @override
  String get camerasOther => 'Other camera';

  @override
  String get camerasRtspTitle => 'Camera stream';

  @override
  String get camerasRtspHelper => 'Login goes below, not in the link';

  @override
  String get camerasRtspMain => 'Stream link';

  @override
  String get camerasRtspHint => 'rtsp://192.168.1.20:554/stream1';

  @override
  String get camerasRtspSub => 'Optional small stream';

  @override
  String get camerasRtspInvalid => 'Starts with rtsp://';

  @override
  String camerasReady(String name) {
    return '$name is ready';
  }

  @override
  String get camerasChooseTitle => 'Choose cameras';

  @override
  String get camerasChooseHelper => 'Each one becomes its own camera';

  @override
  String get camerasChooseAll => 'Select all';

  @override
  String get camerasChooseNone => 'Clear';

  @override
  String get camerasChooseEmpty => 'No cameras to add';

  @override
  String get camerasChannelBattery => 'Battery';

  @override
  String get camerasChannelPtz => 'Pan & tilt';

  @override
  String camerasAddSelected(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Add $count',
      zero: 'Add',
    );
    return '$_temp0';
  }

  @override
  String camerasAddingMany(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Adding $count cameras',
      one: 'Adding 1 camera',
    );
    return '$_temp0';
  }

  @override
  String camerasReadyMany(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras ready',
      one: '1 camera ready',
    );
    return '$_temp0';
  }

  @override
  String get camerasPhoneOnlyLimit => 'Alerts only while Camstead is open';

  @override
  String get camerasWatchLive => 'Watch live';

  @override
  String camerasSomeFailed(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count couldn\'t be added',
      one: '1 couldn\'t be added',
    );
    return '$_temp0';
  }

  @override
  String get camerasNewCamera => 'New camera';

  @override
  String get camerasNewCameraHelper => 'Not on your Wi-Fi yet? Set it up here';

  @override
  String get camerasStickerTitle => 'Scan its sticker';

  @override
  String get camerasStickerHelper => 'The QR code under the camera';

  @override
  String get camerasStickerCode => 'Or type its last 4 characters';

  @override
  String get camerasStickerBad => 'That\'s not a camera sticker';

  @override
  String get camerasStickerTypeInstead => 'Type its last 4 characters below';

  @override
  String get camerasWifiTitle => 'Your Wi-Fi';

  @override
  String get camerasWifiHelper => 'The camera joins this network';

  @override
  String get camerasWifiName => 'Wi-Fi name';

  @override
  String get camerasWifiPassword => 'Wi-Fi password';

  @override
  String get camerasMakeCode => 'Show code';

  @override
  String get camerasMakeCodeHelper => 'The camera scans it';

  @override
  String get camerasWifiEmptySsid => 'Type your Wi-Fi name';

  @override
  String get camerasWifiSsidTooLong => 'That Wi-Fi name is too long';

  @override
  String get camerasWifiPasswordTooLong => 'That password is too long';

  @override
  String get camerasWifiNotLatin1 => 'The camera can\'t read a character in it';

  @override
  String get camerasWifiUnsupported => 'The camera can\'t read < or >';

  @override
  String get camerasWifiUnavailable => 'This phone can\'t make the code';

  @override
  String get camerasCodeTitle => 'Show it to the camera';

  @override
  String camerasCodeFor(String code, String ssid) {
    return 'Camera $code · $ssid';
  }

  @override
  String get camerasCodeQr => 'Wi-Fi code for the camera';

  @override
  String get camerasCodeStepUnplug => 'Unplug the camera';

  @override
  String get camerasCodeStepHold => 'Hold this 20 cm from its lens';

  @override
  String get camerasCodeStepPower => 'Plug it in and wait a minute';

  @override
  String get camerasCodeFind => 'Find it';

  @override
  String get camerasCodeEdit => 'Edit Wi-Fi';

  @override
  String get camerasSetUp => 'Set up';

  @override
  String get camerasBleTitle => 'Setting up';

  @override
  String get camerasBleHelper => 'Over Bluetooth';

  @override
  String get camerasBleScanning => 'Looking for the camera';

  @override
  String get camerasBleConnecting => 'Connecting';

  @override
  String get camerasBleHandshake => 'Securing the link';

  @override
  String get camerasBleSending => 'Sending your Wi-Fi';

  @override
  String get camerasBleTrying => 'Your camera is trying your Wi-Fi';

  @override
  String get camerasBleRejected => 'It couldn\'t join. Check the password.';

  @override
  String get camerasBleOff => 'Turn on Bluetooth and try again';

  @override
  String get camerasBleDenied => 'Camstead needs Bluetooth to set it up';

  @override
  String get camerasBleNotFound =>
      'No camera found. Reset it and keep it close.';

  @override
  String get camerasBleFailed => 'That didn\'t work';

  @override
  String get camerasBleRetry => 'Try again';

  @override
  String get camerasBleUseQr => 'Use QR';

  @override
  String get camerasWifiThisPhone => 'This phone\'s Wi-Fi';

  @override
  String get camerasWifiChange => 'Change';

  @override
  String get camerasWifiChecking => 'Finding your Wi-Fi';

  @override
  String get camerasWifiAllowLocation => 'Allow location to fill it in';

  @override
  String get camerasWifiDetect => 'Detect Wi-Fi';

  @override
  String get camerasWifiOpenSettings => 'Open settings';

  @override
  String get camerasJoinTitle => 'Joining your Wi-Fi';

  @override
  String get camerasJoinHelper => 'Keep the camera plugged in';

  @override
  String get camerasJoinLooking => 'Looking for it on your network';

  @override
  String get camerasJoinAdding => 'Adding your camera';

  @override
  String get camerasJoinNotFound => 'It didn\'t show up on your Wi-Fi';

  @override
  String get camerasJoinNoHub => 'Can\'t reach the hub';

  @override
  String get camerasJoinLookAgain => 'Look again';

  @override
  String camerasStatusWatching(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras watching',
      one: '1 camera watching',
    );
    return '$_temp0';
  }

  @override
  String camerasStatusOffline(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras offline',
      one: '1 camera offline',
    );
    return '$_temp0';
  }

  @override
  String get camerasStatusNone => 'No cameras yet';

  @override
  String get camerasStatusDeviceOff => 'Notifications off on this phone';

  @override
  String get camerasStatusDeviceOffComputer =>
      'Notifications off on this computer';

  @override
  String get camerasTapoAccountHint => 'Use its Tapo Camera Account';

  @override
  String get camerasTapoGuide => 'Show how';

  @override
  String get camerasStatusTurnOn => 'Turn on';

  @override
  String get camerasWhatsOn => 'What\'s on';

  @override
  String get camerasWhatsOnCameras => 'Cameras';

  @override
  String get camerasWhatsOnAlerts => 'Alerts';

  @override
  String get camerasWhatsOnAway => 'Away from home';

  @override
  String get camerasWhatsOnOn => 'On';

  @override
  String get camerasWhatsOnOff => 'Off';

  @override
  String get camerasWhatsOnPhoneOff => 'Off on this phone';

  @override
  String get camerasWhatsOnComputerOff => 'Off on this computer';

  @override
  String camerasWhatsOnAllOnline(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count watching',
      one: '1 watching',
    );
    return '$_temp0';
  }

  @override
  String get camerasDemoBanner => 'This is a demo';

  @override
  String get camerasDemoSetUp => 'Set up';

  @override
  String camerasKindFirst(String kind) {
    String _temp0 = intl.Intl.selectLogic(kind, {
      'person': 'People',
      'visitor': 'Visitors',
      'pet': 'Pets',
      'vehicle': 'Cars',
      'cry': 'Crying',
      'sound': 'Loud sounds',
      'other': 'Motion',
    });
    return '$_temp0';
  }

  @override
  String camerasKindRest(String kind) {
    String _temp0 = intl.Intl.selectLogic(kind, {
      'person': 'people',
      'visitor': 'visitors',
      'pet': 'pets',
      'vehicle': 'cars',
      'cry': 'crying',
      'sound': 'loud sounds',
      'other': 'motion',
    });
    return '$_temp0';
  }

  @override
  String camerasKindsTwo(String first, String second) {
    return '$first, $second';
  }

  @override
  String camerasKindsMore(String first, int n) {
    return '$first and $n more';
  }

  @override
  String get camerasOn => 'On';

  @override
  String get camerasOff => 'Off';

  @override
  String get camerasOfflineTitle => 'Camera offline';

  @override
  String get camerasOfflineReason => 'The hub can\'t reach it';

  @override
  String get camerasOfflineReasonPhone => 'This phone can\'t reach it';

  @override
  String get camerasOfflineReasonComputer => 'This computer can\'t reach it';

  @override
  String get camerasOfflinePower => 'Is it plugged in?';

  @override
  String get camerasOfflineWifi => 'Is it on your Wi-Fi?';

  @override
  String get camerasOfflineCheck => 'Check it';

  @override
  String get camerasOfflineStill => 'Still offline';

  @override
  String camerasOfflineBack(String camera) {
    return '$camera is back';
  }

  @override
  String get camerasRoomFrontDoor => 'Front door';

  @override
  String get camerasRoomBackyard => 'Backyard';

  @override
  String get camerasRoomLiving => 'Living room';

  @override
  String get camerasRoomGarage => 'Garage';

  @override
  String get camerasRoomBaby => 'Baby\'s room';

  @override
  String get cardTitle => 'SD card';

  @override
  String get cardHint => 'Recording, schedule, space';

  @override
  String get cardUnsupported => 'This camera has no card slot';

  @override
  String get cardStateReady => 'Ready';

  @override
  String get cardStateUnformatted => 'Needs formatting';

  @override
  String get cardStateUnmounted => 'Can\'t be used';

  @override
  String get cardStateNone => 'No card';

  @override
  String get cardReadyHint => 'Recording to the card';

  @override
  String get cardUnformattedHint => 'It can\'t record until it\'s formatted';

  @override
  String get cardUnmountedHint => 'The camera can\'t read this card';

  @override
  String get cardNoneHint => 'Put a card in to record on the camera';

  @override
  String cardUsed(String used, String total) {
    return '$used of $total GiB used';
  }

  @override
  String cardFree(String free) {
    return '$free GiB free';
  }

  @override
  String cardSize(String total) {
    return '$total GiB card';
  }

  @override
  String get cardOverwrite => 'Overwrite when full';

  @override
  String get cardOverwriteOn => 'Deletes the oldest recordings';

  @override
  String get cardOverwriteOff => 'Stops recording when full';

  @override
  String get cardStreams => 'Records';

  @override
  String get cardStreamsBoth => 'HD and Standard';

  @override
  String get cardStreamsMain => 'HD';

  @override
  String get cardStreamsSub => 'Standard';

  @override
  String get cardFormat => 'Format';

  @override
  String get cardFormatHint => 'Erases every recording on the card';

  @override
  String get cardFormatOwnerOnly => 'Only the owner formats the card';

  @override
  String get cardFormatConfirm1 => 'Format this card?';

  @override
  String get cardFormatConfirm1Helper => 'Every recording on it is erased.';

  @override
  String get cardContinue => 'Continue';

  @override
  String get cardFormatConfirm2 => 'Erase all recordings?';

  @override
  String get cardFormatConfirm2Helper => 'This can\'t be undone.';

  @override
  String get cardFormatHold => 'Erase all';

  @override
  String get cardFormatHoldHint => 'Hold to format';

  @override
  String get cardFormatting => 'Formatting…';

  @override
  String get cardFormattingHint => 'This can take a few minutes';

  @override
  String get cardFormatted => 'Card formatted';

  @override
  String get cardSaved => 'Saved';

  @override
  String get cardChanged => 'The card changed. Showing the latest';

  @override
  String get cardFormatOffline => 'No answer. It may still be formatting';

  @override
  String cardActivityFormatted(String subject) {
    return 'Formatted the card in $subject';
  }

  @override
  String get cardPageRecording => 'Recording';

  @override
  String get cardPageWeek => 'Schedule';

  @override
  String get cardPageStorage => 'Storage';

  @override
  String get clipAudioRecord => 'Record audio';

  @override
  String get clipAudioHint => 'The camera\'s sound in clips and 24/7';

  @override
  String get clipAudioNone => 'The camera sends no audio';

  @override
  String get clipAudioCameraOff => 'The camera\'s Record audio is off';

  @override
  String get clipAudioFollows => 'Also needs the camera\'s Record audio';

  @override
  String clipAudioRecordHint(int minutes) {
    return 'With sound · Up to $minutes min';
  }

  @override
  String clipAudioStoppedTime(int minutes) {
    return 'Stopped at $minutes min · Saved';
  }

  @override
  String get clipAudioStoppedSize => 'Size limit reached · Saved';

  @override
  String get clipAudioStoppedDisk => 'The hub\'s disk is full · Saved';

  @override
  String get clipAudioStoppedDiskPhone => 'This phone is full · Saved';

  @override
  String get clipAudioStoppedPrivacy => 'Privacy mode on · Saved';

  @override
  String get clipExportAction => 'Export';

  @override
  String get clipExportTitle => 'Export 24/7 video';

  @override
  String get clipExportFrom => 'From';

  @override
  String get clipExportTo => 'To';

  @override
  String get clipExportLength => 'Length';

  @override
  String get clipExportCap => 'Up to 1 hour, in one file';

  @override
  String get clipExportPreparing => 'Joining the minutes…';

  @override
  String get clipExportDownloading => 'Downloading…';

  @override
  String get clipExportReady => 'Ready';

  @override
  String get clipExportWithSound => 'With sound';

  @override
  String clipExportSkipped(String length) {
    return '$length without video left out';
  }

  @override
  String get clipExportNoVideo => 'No 24/7 video in that span';

  @override
  String get clipExportDiskFull => 'The hub\'s disk is full';

  @override
  String get clipExportBusy => 'Another export is on its way';

  @override
  String get clipExportTooLong => 'Pick up to 1 hour';

  @override
  String get cloudAiTitle => 'Cloud AI';

  @override
  String get cloudAiSettingsHint => 'Descriptions, summaries and Ask';

  @override
  String get cloudAiDescribe => 'Describe events';

  @override
  String get cloudAiPrivacyNote =>
      'Alert pictures go to Anthropic to be described';

  @override
  String get cloudAiConsentTitle => 'Use Anthropic\'s AI?';

  @override
  String get cloudAiConsentHelper =>
      'Pictures go to Anthropic, never kept by us';

  @override
  String get cloudAiConsentTurnOn => 'Turn on';

  @override
  String get cloudAiConsentNotNow => 'Not now';

  @override
  String get cloudAiOwnerOnly => 'Only the owner can switch this';

  @override
  String get cloudAiPausedOnHub => 'Paused until you turn it on again';

  @override
  String cloudAiQuestionsLeft(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count questions left today',
      one: '1 question left today',
      zero: 'No questions left today',
    );
    return '$_temp0';
  }

  @override
  String get cloudAiSignInTitle => 'Sign in first';

  @override
  String get cloudAiSignInHelper => 'Cloud AI belongs to your account';

  @override
  String get cloudAiOfflineTitle => 'Cloud AI is offline';

  @override
  String get cloudAiOfflineHelper => 'Try again in a little while';

  @override
  String get cloudAiNotAvailable => 'Not available';

  @override
  String get cloudAiUpsellTitle => 'Add Cloud AI';

  @override
  String get cloudAiAddsDescriptions => 'Descriptions on any hub, phones too';

  @override
  String get cloudAiAddsSummary => 'A summary of each day';

  @override
  String get cloudAiAddsAsk => 'Ask about your cameras';

  @override
  String get cloudAiLocalNote =>
      'Capable hubs still caption events for free without it';

  @override
  String get cloudAiSeePlans => 'See plans';

  @override
  String get cloudAiPlanRequired => 'Your plan has no Cloud AI';

  @override
  String get cloudAiToday => 'Today';

  @override
  String get cloudAiTodayPending => 'Writing today\'s summary';

  @override
  String get cloudAiTodayNone => 'Nothing to sum up yet';

  @override
  String cloudAiTodayEvents(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count events',
      one: '1 event',
    );
    return '$_temp0';
  }

  @override
  String get cloudAiAsk => 'Ask';

  @override
  String get cloudAiAskTitle => 'Ask your cameras';

  @override
  String get cloudAiAskEmptyTitle => 'Ask about your days';

  @override
  String get cloudAiAskEmptyHelper => 'Answers come from the last 30 days';

  @override
  String get cloudAiAskHint => 'Was anything delivered today?';

  @override
  String get cloudAiAskSend => 'Send';

  @override
  String get cloudAiAskLimit => 'No questions left today';

  @override
  String get cloudAiDayDescriptions => 'Descriptions today';

  @override
  String get cloudAiDayQuestions => 'Questions today';

  @override
  String cloudAiDayOf(int used, int cap) {
    final intl.NumberFormat usedNumberFormat = intl.NumberFormat.decimalPattern(
      localeName,
    );
    final String usedString = usedNumberFormat.format(used);
    final intl.NumberFormat capNumberFormat = intl.NumberFormat.decimalPattern(
      localeName,
    );
    final String capString = capNumberFormat.format(cap);

    return '$usedString of $capString';
  }

  @override
  String cloudAiDayResets(String time) {
    return 'Starts over at $time';
  }

  @override
  String get cloudAiDayLimit => 'No more descriptions today';

  @override
  String cloudAiMoreADay(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return '$countString descriptions a day';
  }

  @override
  String get cloudRecordingTitle => 'Cloud recording';

  @override
  String get cloudRecordingSettingsHint => 'Clips kept in Camstead cloud';

  @override
  String cloudRecordingCameraCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras',
      one: '1 camera',
      zero: 'Off',
    );
    return '$_temp0';
  }

  @override
  String get cloudRecordingSignInTitle => 'Sign in first';

  @override
  String get cloudRecordingSignInHelper => 'Plans belong to your account';

  @override
  String get cloudRecordingUnavailableTitle => 'Not on this helper';

  @override
  String get cloudRecordingUnavailableHelper => 'Your helper doesn\'t offer it';

  @override
  String get cloudRecordingCameras => 'Cameras';

  @override
  String get cloudRecordingOff => 'Off';

  @override
  String get cloudRecordingEndedShort => 'Ended';

  @override
  String cloudRecordingPerMonth(String price) {
    return '$price a month';
  }

  @override
  String get cloudRecordingAMonth => 'a month';

  @override
  String get cloudRecordingWaitingPayment => 'Waiting for payment';

  @override
  String cloudRecordingClipsUntil(String date) {
    return 'Clips until $date';
  }

  @override
  String get cloudRecordingRecordingNow => 'Uploading now';

  @override
  String get cloudRecordingBundle => 'Cloud plan';

  @override
  String cloudRecordingBundleCameras(int recorded, int total) {
    String _temp0 = intl.Intl.pluralLogic(
      total,
      locale: localeName,
      other: '$total cameras',
      one: '1 camera',
    );
    return '$recorded of $_temp0 recorded';
  }

  @override
  String get cloudRecordingIncluded => 'Included';

  @override
  String get cloudRecordingLeftOut => 'Left out';

  @override
  String get cloudRecordingStarting => 'Starting soon';

  @override
  String get cloudRecordingHubStarting => 'Starting on your hub';

  @override
  String get cloudRecordingHubStartingPhone => 'Starting on this phone';

  @override
  String get cloudRecordingHubLate => 'Your hub hasn\'t started';

  @override
  String get cloudRecordingHubLatePhone => 'This phone hasn\'t started';

  @override
  String get cloudRecordingAfterLink => 'After you link';

  @override
  String get cloudRecordingIncludedHelper => 'No extra charge for this camera';

  @override
  String get cloudRecordingCover => 'Record to cloud';

  @override
  String cloudRecordingCoverKept(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count days',
      one: '1 day',
    );
    return 'Event clips kept $_temp0';
  }

  @override
  String get cloudRecordingYourPlan => 'Your plan';

  @override
  String get cloudRecordingRoundedUp => 'Camera prices added, rounded up';

  @override
  String get cloudRecordingLapseTitle => 'If a plan ends';

  @override
  String get cloudRecordingLapseUploads => 'Uploads stop at once';

  @override
  String get cloudRecordingLapseHub => 'Your hub keeps recording locally';

  @override
  String get cloudRecordingLapseClips => 'Cloud clips stay 30 days';

  @override
  String get cloudRecordingManage => 'Manage';

  @override
  String get cloudRecordingClips => 'Cloud clips';

  @override
  String get cloudRecordingStreams => 'Streams';

  @override
  String get cloudRecordingStreamMain => 'HD';

  @override
  String get cloudRecordingStreamSub => 'Standard';

  @override
  String get cloudRecordingStreamMainHint => 'Full picture, bigger files';

  @override
  String get cloudRecordingStreamSubHint => 'Smaller files, less detail';

  @override
  String get cloudRecordingSingleStream =>
      'This camera sends one stream at a time';

  @override
  String get cloudRecordingRecord => 'Record';

  @override
  String get cloudRecordingEvents => 'Events';

  @override
  String get cloudRecordingContinuous => '24/7';

  @override
  String get cloudRecordingSchedule => 'Schedule';

  @override
  String get cloudRecordingKeep => 'Keep for';

  @override
  String cloudRecordingDays(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count days',
      one: '1 day',
    );
    return '$_temp0';
  }

  @override
  String cloudRecordingDaysShort(int count) {
    return '${count}d';
  }

  @override
  String get cloudRecordingWhen => 'When';

  @override
  String get cloudRecordingWhileAway => 'While Away';

  @override
  String get cloudRecordingWhileHome => 'While Home';

  @override
  String get cloudRecordingHours => 'Hours';

  @override
  String get cloudRecordingAllDay => 'All day';

  @override
  String get cloudRecordingScheduleTitle => 'Record when';

  @override
  String cloudRecordingKept(String size) {
    return '$size kept';
  }

  @override
  String cloudRecordingUploaded(String size) {
    return '$size uploaded a month';
  }

  @override
  String get cloudRecordingEstimated =>
      'Estimated until real usage is measured';

  @override
  String cloudRecordingUploadWarning(String rate) {
    return 'Needs $rate of home upload, all day';
  }

  @override
  String cloudRecordingAllCameras(String price) {
    return 'All cameras: $price a month';
  }

  @override
  String cloudRecordingUpFrom(String price) {
    return 'Up from $price';
  }

  @override
  String cloudRecordingDownFrom(String price) {
    return 'Down from $price';
  }

  @override
  String get cloudRecordingTooLarge => 'Too large for one plan';

  @override
  String get cloudRecordingTooLargeHelper => 'Keep fewer days or one stream';

  @override
  String get cloudRecordingSubscribe => 'Subscribe';

  @override
  String get cloudRecordingUpdate => 'Update';

  @override
  String get cloudRecordingRemove => 'Remove';

  @override
  String get cloudRecordingRemoveTitle => 'Stop cloud recording?';

  @override
  String get cloudRecordingRemoveHelper =>
      'Clips already uploaded stay 30 days';

  @override
  String get cloudRecordingSaved => 'Plan saved';

  @override
  String get cloudRecordingRemoved => 'Plan removed';

  @override
  String get cloudRecordingPaymentWaiting => 'Saved, waiting for payment';

  @override
  String get cloudRecordingNotOwner => 'The link isn\'t ready yet';

  @override
  String get cloudRecordingUnavailable => 'Cloud recording isn\'t available';

  @override
  String cloudRecordingEnded(String date) {
    return 'Ended, clips until $date';
  }

  @override
  String get cloudRecordingClipsNone => 'No cloud clips yet';

  @override
  String get cloudRecordingClipsEmptyDay => 'Nothing uploaded this day';

  @override
  String get cloudRecordingClipsUnavailable => 'Cloud clips unavailable';

  @override
  String get cloudRecordingClipsUnavailableHelper =>
      'Can\'t reach Camstead cloud';

  @override
  String cloudRecordingClipCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count clips',
      one: '1 clip',
    );
    return '$_temp0';
  }

  @override
  String get cloudRecordingShare => 'Share';

  @override
  String get cloudRecordingKindEvent => 'Event';

  @override
  String get cloudRecordingKindContinuous => '24/7';

  @override
  String get cloudRecordingSelfUploadStream =>
      'Your camera uploads one stream itself';

  @override
  String get cloudRecordingSelfUploadNote =>
      'Without a hub, clips aren\'t end-to-end encrypted';

  @override
  String get cloudRecordingSelfUploading => 'Your camera uploads itself';

  @override
  String get cloudRecordingLapseCard => 'The camera\'s card keeps recording';

  @override
  String get cloudRecordingSelfUploadEncrypted => 'Encrypted with your key';

  @override
  String get cloudRecordingKeysTitle => 'Your key';

  @override
  String get cloudRecordingKeysEncrypt => 'Encrypt with your key';

  @override
  String get cloudRecordingKeysEncryptHelper =>
      'Sealed on arrival, not end to end';

  @override
  String get cloudRecordingKeysSave => 'Save key file';

  @override
  String get cloudRecordingKeysRotate => 'New key';

  @override
  String get cloudRecordingKeysImport => 'Import key file';

  @override
  String get cloudRecordingKeysRestore => 'Restore your keys';

  @override
  String get cloudRecordingKeysRestoreHelper => 'Needs your recovery code';

  @override
  String get cloudRecordingKeysAnyone =>
      'Anyone with the key file can open your clips';

  @override
  String get cloudRecordingKeysSaveTitle => 'Save your key file';

  @override
  String get cloudRecordingKeysSaveAction => 'Save file';

  @override
  String get cloudRecordingKeysRotateTitle => 'Make a new key?';

  @override
  String get cloudRecordingKeysRotateHelper =>
      'New clips use it, older ones still open';

  @override
  String get cloudRecordingKeysImportHelper =>
      'Choose the file or paste its text';

  @override
  String get cloudRecordingKeysImportField => 'Key file text';

  @override
  String get cloudRecordingKeysChoose => 'Choose file';

  @override
  String get cloudRecordingKeysImportAction => 'Import';

  @override
  String get cloudRecordingKeysCodeTitle => 'Enter your recovery code';

  @override
  String get cloudRecordingKeysCodeAction => 'Unlock';

  @override
  String get cloudRecordingKeysCodeHelper =>
      'Only this code opens your keys on a new device';

  @override
  String get cloudRecordingKeysOn => 'Uploads now sealed with your key';

  @override
  String get cloudRecordingKeysOff => 'New clips aren\'t sealed with your key';

  @override
  String get cloudRecordingKeysRotated => 'New clips use the new key';

  @override
  String cloudRecordingKeysImported(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count keys added',
      one: '1 key added',
    );
    return '$_temp0';
  }

  @override
  String get cloudRecordingKeysNothingNew => 'No new keys in that file';

  @override
  String get cloudRecordingKeysRestored => 'Your keys are on this device';

  @override
  String get cloudRecordingKeysWrongCode => 'Wrong recovery code';

  @override
  String get cloudRecordingKeysBadFile => 'Not a Camstead key file';

  @override
  String get cloudRecordingKeysNoCopy => 'No keys saved in the cloud';

  @override
  String get cloudRecordingNeedsKeyTitle => 'This clip needs your key';

  @override
  String get cloudRecordingNeedsKeyHelper =>
      'Use your recovery code or a key file';

  @override
  String get cloudRecordingNeedsKeyCode => 'Use code';

  @override
  String get cloudRecordingNeedsKeyFile => 'Key file';

  @override
  String cloudVideoTitle(String maker) {
    return 'Video through $maker';
  }

  @override
  String cloudVideoLine(String maker) {
    return 'Live video goes through $maker\'s servers';
  }

  @override
  String get cloudVideoAway => 'When it doesn\'t answer at home';

  @override
  String get cloudVideoTurnOn => 'Turn on';

  @override
  String get cloudVideoNotNow => 'Not now';

  @override
  String cloudVideoOff(String maker) {
    return '$maker video is off';
  }

  @override
  String get cloudVideoOffHelper => 'Turn it on in settings';

  @override
  String get cloudVideoOffHelperViewer => 'The owner can turn it on';

  @override
  String get cloudVideoSettings => 'Settings';

  @override
  String cloudVideoSignInTitle(String maker) {
    return 'Sign in to $maker';
  }

  @override
  String get cloudVideoEmail => 'Email';

  @override
  String get cloudVideoSignIn => 'Sign in';

  @override
  String cloudVideoSigningIn(String maker) {
    return 'Signing in to $maker';
  }

  @override
  String cloudVideoCodeTitle(String maker) {
    return 'Enter $maker\'s code';
  }

  @override
  String cloudVideoCodeSentTo(String maker, String sentTo) {
    return '$maker sent a code to $sentTo';
  }

  @override
  String cloudVideoCodeSent(String maker) {
    return '$maker sent you a code';
  }

  @override
  String get cloudVideoCode => 'Code';

  @override
  String get cloudVideoVerify => 'Verify';

  @override
  String get cloudVideoCodeWrong => 'That code didn\'t work';

  @override
  String get cloudVideoAuthFailed => 'Email or password is wrong';

  @override
  String get cloudVideoEmailMissing => 'Enter your email';

  @override
  String get cloudVideoPasswordMissing => 'Enter your password';

  @override
  String cloudVideoSignInAgain(String maker) {
    return 'Sign in to $maker again';
  }

  @override
  String get cloudVideoSignedIn => 'Signed in';

  @override
  String get cloudVideoArloHomekit =>
      'Works without Arlo\'s cloud through HomeKit';

  @override
  String cloudVideoPasswordKept(String maker) {
    return 'Kept on your hub, sent only to $maker';
  }

  @override
  String get cloudVideoBlinkNote => 'No Blink plan needed; 5 minutes a view';

  @override
  String cloudVideoPasswordKeptPhone(String maker) {
    return 'Kept on this phone, sent only to $maker';
  }

  @override
  String get codecTitle => 'Video format';

  @override
  String get codecH265Hint => 'This camera sends H.265';

  @override
  String get codecSwitchTitle => 'Switch to H.264?';

  @override
  String get codecSwitchHelper => 'Every device plays H.264.';

  @override
  String get codecSwitch => 'Switch';

  @override
  String get codecSwitched => 'Now H.264';

  @override
  String get errorOfflinePhone => 'Camstead couldn\'t start. Reopen it.';

  @override
  String get errorDiskFullPhone => 'This phone is full';

  @override
  String get offlineTitlePhone => 'Starting again';

  @override
  String get appName => 'Camstead';

  @override
  String get navCameras => 'Cameras';

  @override
  String get navHistory => 'History';

  @override
  String get navSettings => 'Settings';

  @override
  String get commonRetry => 'Retry';

  @override
  String get commonOpenSettings => 'Open settings';

  @override
  String get commonCancel => 'Cancel';

  @override
  String get commonDone => 'Done';

  @override
  String get commonSave => 'Save';

  @override
  String get commonContinue => 'Continue';

  @override
  String get commonRemove => 'Remove';

  @override
  String get commonBack => 'Back';

  @override
  String get commonClose => 'Close';

  @override
  String get commonShare => 'Share';

  @override
  String get commonCopyLink => 'Copy link';

  @override
  String get commonLinkCopied => 'Link copied';

  @override
  String get commonRename => 'Rename';

  @override
  String get commonName => 'Name';

  @override
  String get commonOwner => 'Owner';

  @override
  String get commonMember => 'Member';

  @override
  String get commonThisPhone => 'This phone';

  @override
  String get commonThisDevice => 'This device';

  @override
  String get commonPhoneCantRunHub => 'This phone can\'t run the hub';

  @override
  String get commonDemo => 'Demo';

  @override
  String commonRange(String start, String end) {
    return '$start to $end';
  }

  @override
  String get commonLoading => 'Loading';

  @override
  String get commonNotSet => 'Not set';

  @override
  String get errorOffline => 'Can\'t reach your hub';

  @override
  String get errorUnauthorized => 'This device was removed';

  @override
  String get errorForbidden => 'Your role can\'t do that';

  @override
  String get errorOutsideHours => 'Outside your hours';

  @override
  String get errorRelayLimit => 'Relay limit reached';

  @override
  String get errorNotFound => 'It\'s gone';

  @override
  String get errorInvalid => 'That didn\'t work';

  @override
  String get errorPairingCode => 'Code expired. Get a new one';

  @override
  String get errorCameraOffline => 'Camera is offline';

  @override
  String get errorCameraAuth => 'Wrong camera password';

  @override
  String get errorUnsupported => 'This camera can\'t do that';

  @override
  String get errorRateLimited => 'Too many tries. Wait a bit';

  @override
  String get errorClipRecording => 'Still recording. Try soon';

  @override
  String get errorPinMismatch => 'Hub identity doesn\'t match';

  @override
  String get errorInvalidLink => 'Not a Camstead code';

  @override
  String get errorHubMismatch => 'That\'s a different hub';

  @override
  String get errorGeneric => 'Something went wrong';

  @override
  String get errorDiskFull => 'The hub\'s disk is full';

  @override
  String errorHubRemoved(String hub) {
    return '$hub removed this device';
  }

  @override
  String get offlineTitle => 'Hub out of reach';

  @override
  String get offlineHelper => 'Showing the last pictures';

  @override
  String get offlineTryAgain => 'Try again';

  @override
  String get offlineChangeAtHome => 'Change this on your home Wi-Fi';

  @override
  String get offlineUpdatedJustNow => 'Offline · updated just now';

  @override
  String offlineUpdatedMinutes(int n) {
    return 'Offline · updated $n min ago';
  }

  @override
  String offlineUpdatedHours(int n) {
    return 'Offline · updated $n h ago';
  }

  @override
  String offlineUpdatedOn(String when) {
    return 'Offline · updated $when';
  }

  @override
  String get linkOnline => 'Live';

  @override
  String get linkConnecting => 'Connecting';

  @override
  String get linkOffline => 'Offline';

  @override
  String get linkHome => 'At home';

  @override
  String get linkVpn => 'VPN';

  @override
  String get linkAway => 'Away';

  @override
  String get linkCantReach => 'Can\'t reach';

  @override
  String get linkSignedOut => 'Signed out';

  @override
  String get linkHomeTitle => 'Connected at home';

  @override
  String get linkVpnTitle => 'Connected through VPN';

  @override
  String get linkAwayTitle => 'Connected away from home';

  @override
  String get linkConnectingTitle => 'Connecting to hub';

  @override
  String get linkCantReachTitle => 'Can\'t reach hub';

  @override
  String get linkSignedOutTitle => 'Signed out of hub';

  @override
  String get linkWhyHome => 'On your home network';

  @override
  String get linkWhyVpn => 'Through your private network';

  @override
  String get linkWhyAway => 'Through the internet, not your Wi-Fi';

  @override
  String get linkWhyConnecting => 'Finding your hub';

  @override
  String get linkWhyPhoneOffline => 'This phone is offline';

  @override
  String get linkWhyHomeOnly => 'Your hub is set to Home only';

  @override
  String get linkWhyHubOff => 'Your hub may be off or offline';

  @override
  String get linkWhySignedOut => 'Your hub removed this phone';

  @override
  String get linkTipPhoneOffline => 'Check Wi-Fi or mobile data';

  @override
  String get linkTipHubOff => 'Check the hub has power and internet';

  @override
  String get linkTipSignedOut => 'Pair this phone again';

  @override
  String get linkSeenJustNow => 'Last seen just now';

  @override
  String linkSeenMinutes(int n) {
    return 'Last seen $n min ago';
  }

  @override
  String linkSeenHours(int n) {
    return 'Last seen $n h ago';
  }

  @override
  String linkSeenOn(String when) {
    return 'Last seen $when';
  }

  @override
  String get linkNeedsHub => 'Needs the hub';

  @override
  String get timeJustNow => 'Just now';

  @override
  String timeMinutesAgo(int n) {
    return '$n min ago';
  }

  @override
  String timeHoursAgo(int n) {
    return '$n h ago';
  }

  @override
  String get timeToday => 'Today';

  @override
  String get timeYesterday => 'Yesterday';

  @override
  String timeSeconds(int n) {
    return '$n s';
  }

  @override
  String timeMinutes(int m, int s) {
    return '$m min $s s';
  }

  @override
  String get timeOngoing => 'Now';

  @override
  String get kindMotion => 'Motion';

  @override
  String get kindPerson => 'Person';

  @override
  String get kindPeople => 'People';

  @override
  String get kindPet => 'Pet';

  @override
  String get kindPets => 'Pets';

  @override
  String get kindVehicle => 'Vehicle';

  @override
  String get kindVehicles => 'Vehicles';

  @override
  String get kindVisitor => 'Visitor';

  @override
  String get kindCry => 'Crying';

  @override
  String get kindSound => 'Loud sound';

  @override
  String get kindSounds => 'Sounds';

  @override
  String get kindBicycle => 'Bicycle';

  @override
  String get kindCar => 'Car';

  @override
  String get kindMotorcycle => 'Motorcycle';

  @override
  String get kindBus => 'Bus';

  @override
  String get kindTruck => 'Truck';

  @override
  String get kindBird => 'Bird';

  @override
  String get kindCat => 'Cat';

  @override
  String get kindDog => 'Dog';

  @override
  String get kindHorse => 'Horse';

  @override
  String get kindSheep => 'Sheep';

  @override
  String get kindCow => 'Cow';

  @override
  String get kindBear => 'Bear';

  @override
  String get modeHome => 'Home';

  @override
  String get modeAway => 'Away';

  @override
  String get modeHomeCard => 'I\'m home';

  @override
  String get modeAwayCard => 'I\'m away';

  @override
  String get modeHomeHelper => 'Alerts off';

  @override
  String get modeAwayHelper => 'Alerts on';

  @override
  String get devMenuTitle => 'Dev menu';

  @override
  String get devGallery => 'Components';

  @override
  String get devThemes => 'Theme check';

  @override
  String get devDemoMode => 'Demo mode';

  @override
  String get devReset => 'Reset app';

  @override
  String get devResetDone => 'App reset';

  @override
  String get galleryButtons => 'Buttons';

  @override
  String get galleryChips => 'Chips';

  @override
  String get gallerySegmented => 'Segmented';

  @override
  String get galleryBadges => 'Badges';

  @override
  String get galleryCards => 'Cards and rows';

  @override
  String get gallerySkeleton => 'Loading';

  @override
  String get galleryToasts => 'Toasts';

  @override
  String get galleryHold => 'Hold to confirm';

  @override
  String get galleryEmpty => 'Empty state';

  @override
  String get galleryLoading => 'Loading';

  @override
  String get galleryPrimary => 'Primary';

  @override
  String get gallerySecondary => 'Secondary';

  @override
  String get galleryGhost => 'Ghost';

  @override
  String get galleryDestructive => 'Delete';

  @override
  String get galleryToastInfo => 'Saved';

  @override
  String get galleryToastError => 'Can\'t reach hub';

  @override
  String get galleryToastSuccess => 'Camera added';

  @override
  String get errorMicrophonePermission => 'Allow microphone access';

  @override
  String get errorMicrophoneUnavailable => 'Microphone unavailable';

  @override
  String get errorTalkBusy => 'Someone else is talking';

  @override
  String get errorTalkEnded => 'Talk session ended';

  @override
  String get errorPrivacy => 'Privacy mode is on';

  @override
  String get errorPrivacyUnchanged => 'Camera didn\'t switch';

  @override
  String get errorClaimed => 'Belongs to another home';

  @override
  String get errorNotReset => 'Camera not reset';

  @override
  String get errorNotHome => 'Connect to home Wi-Fi';

  @override
  String get errorRejoinRefused => 'The hub said no';

  @override
  String get errorPlanRequired => 'Needs Plus';

  @override
  String get errorNotLinked => 'Hub isn\'t linked';

  @override
  String get errorBadBackup => 'Wrong recovery code';

  @override
  String get errorNeedsKey => 'This clip needs your key';

  @override
  String get errorNotFresh => 'Only on a new hub';

  @override
  String get errorCloudUnreachable => 'Can\'t reach Camstead cloud';

  @override
  String get errorLocked => 'Set on the hub';

  @override
  String get dayBarBusy => 'Card busy, retrying…';

  @override
  String get dayBarList => 'Show list';

  @override
  String get dayBarListTitle => 'The day\'s video';

  @override
  String get dayBarRun => '24/7 video';

  @override
  String get dayBarCardItem => 'Card recording';

  @override
  String get dayBarCloudItem => 'Cloud clip';

  @override
  String dayBarHours(int h, int m) {
    return '$h h $m min';
  }

  @override
  String dayBarItem(String what, String at, String length) {
    return '$what, $at, $length';
  }

  @override
  String get desktopMenuSettings => 'Settings…';

  @override
  String get desktopMenuWindow => 'Window';

  @override
  String get desktopMenuEdit => 'Edit';

  @override
  String get desktopMenuUndo => 'Undo';

  @override
  String get desktopMenuRedo => 'Redo';

  @override
  String get desktopMenuCut => 'Cut';

  @override
  String get desktopMenuCopy => 'Copy';

  @override
  String get desktopMenuPaste => 'Paste';

  @override
  String get desktopMenuSelectAll => 'Select All';

  @override
  String get desktopMenuClose => 'Close';

  @override
  String get desktopOpen => 'Open';

  @override
  String get desktopKeyringTitle => 'Keyring needed';

  @override
  String get desktopKeyringHelper => 'Camstead keeps its keys in your keyring';

  @override
  String get desktopKeyringFootnote =>
      'Start GNOME Keyring or KWallet, then try again';

  @override
  String get desktopHubUseThis => 'This computer';

  @override
  String get desktopHubUseThisHelper =>
      'No hub? This computer runs your cameras.';

  @override
  String get desktopHubFailed => 'Couldn\'t start on this computer';

  @override
  String get desktopHubCantRun => 'This computer can\'t run the hub';

  @override
  String get desktopHubNeedsKeyring => 'The hub needs your keyring';

  @override
  String get desktopHubFoundTitle => 'A hub runs here';

  @override
  String desktopHubFoundHelper(String name) {
    return '$name already runs on this computer';
  }

  @override
  String get desktopHubSetUpThis => 'Use this computer';

  @override
  String get desktopHubSetUpThisHelper => 'Kept on at home, as the hub';

  @override
  String get desktopHubAnotherComputer => 'Another computer';

  @override
  String get desktopHubThisComputer => 'This computer';

  @override
  String get desktopHubTurnOnTitle => 'Make this computer the hub?';

  @override
  String get desktopHubTurnOnHelper => 'Keep it on at home.';

  @override
  String get desktopHubDone => 'This computer is the hub';

  @override
  String get desktopHubFootnote => 'Keep this computer on and at home.';

  @override
  String get desktopHubForgetTitle => 'Remove computer setup?';

  @override
  String get desktopHubForgetHelper =>
      'Deletes this computer\'s cameras, passwords and clips';

  @override
  String get desktopHubOpenAtLogin => 'Open at login';

  @override
  String get desktopHubNeedsApproval => 'Needs approval';

  @override
  String get desktopHubUnavailable => 'Unavailable';

  @override
  String get desktopHubKeepAwake => 'Keep awake';

  @override
  String get desktopHubKeepAwakeHelper => 'This computer won\'t sleep';

  @override
  String get desktopHubKeepAwakeOffHelper => 'This computer can sleep';

  @override
  String get desktopHubNoTray => 'No tray icon on this desktop';

  @override
  String get desktopHubFirewall => 'Firewall';

  @override
  String get desktopHubFirewallAllowed => 'Allowed';

  @override
  String get desktopHubFirewallBlocked => 'Not allowed';

  @override
  String get desktopHubFirewallPrivate => 'Only on a Private network';

  @override
  String get desktopHubPairPhone => 'Pair a phone';

  @override
  String get desktopHubPairScan => 'Scan it with the Camstead app';

  @override
  String get desktopHubPairAsk => 'Then approve them in People';

  @override
  String desktopHubPairUntil(String time) {
    return 'Works until $time';
  }

  @override
  String get desktopHubPairNew => 'New code';

  @override
  String get desktopHubTrayTooltip => 'Camstead hub';

  @override
  String get desktopHubTrayOpen => 'Open Camstead';

  @override
  String get desktopHubTrayQuit => 'Quit Camstead';

  @override
  String get desktopUpdateAvailable => 'Update available';

  @override
  String get desktopUseAsHubOffHelper => 'Other devices lose these cameras.';

  @override
  String get desktopErrorDiskFull => 'This computer is full';

  @override
  String get desktopClipStoppedDisk => 'This computer is full · Saved';

  @override
  String get desktopHubRecordingTitle => 'Record to this computer';

  @override
  String desktopStorageFree(String size) {
    return '$size free on this computer';
  }

  @override
  String get desktopAdminHubLogin => 'This computer signs in with it';

  @override
  String get desktopAdminNotHubNetwork =>
      'This computer isn\'t on that network';

  @override
  String get desktopTimeFollowsHub => 'It follows this computer\'s time zone';

  @override
  String get desktopAdminSecuredNote => 'Only this computer knows its password';

  @override
  String get desktopAdminResetConfirm2 => 'Remove it from this computer?';

  @override
  String get desktopTimeSync => 'Cameras follow this computer';

  @override
  String get desktopTimeFollows => 'Follows this computer\'s time zone';

  @override
  String get desktopActivityTimeOn => 'Cameras follow this computer\'s time';

  @override
  String get desktopCamerasPasswordHelper => 'It stays on this computer';

  @override
  String desktopCloudPasswordKept(String maker) {
    return 'Kept on this computer, sent only to $maker';
  }

  @override
  String get desktopTuyaSecretKept =>
      'Kept on this computer to sign requests to Tuya';

  @override
  String get desktopVerkadaKeyKept =>
      'Kept on this computer, sent only to Verkada';

  @override
  String get desktopCameraWifiCantFollow => 'This computer couldn\'t follow it';

  @override
  String desktopCameraWifiLostHelper(String ssid) {
    return 'Is this computer on $ssid?';
  }

  @override
  String get desktopCameraWifiPickFootnote =>
      'Pick a network this computer is on';

  @override
  String desktopMoveCamerasLeft(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras still on this computer',
      one: '1 camera still on this computer',
    );
    return '$_temp0';
  }

  @override
  String desktopPairingMoveHelper(int count, String hub) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras from this computer go to $hub.',
      one: '1 camera from this computer goes to $hub.',
    );
    return '$_temp0';
  }

  @override
  String get desktopLockForgotHelper =>
      'This computer\'s cameras are removed and you\'re signed out.';

  @override
  String get detectionTitle => 'Detection';

  @override
  String get detectionHint => 'What counts, how much and where';

  @override
  String get detectionUnsupported => 'This camera can\'t change detection';

  @override
  String get detectionOwnerOnly => 'Only the owner changes these';

  @override
  String get detectionAlwaysOn => 'Always on';

  @override
  String get detectionSensitivity => 'Sensitivity';

  @override
  String get detectionDelay => 'Delay';

  @override
  String detectionSeconds(int n) {
    return '$n s';
  }

  @override
  String get detectionZone => 'Zone';

  @override
  String get detectionZoneWhole => 'Whole picture';

  @override
  String detectionZonePart(int percent) {
    return '$percent % of the picture';
  }

  @override
  String get detectionZoneNone => 'Nowhere';

  @override
  String detectionZoneTitle(String kind) {
    return '$kind zone';
  }

  @override
  String get detectionZoneHelper => 'Paint where it counts';

  @override
  String get detectionZoneDraw => 'Draw';

  @override
  String get detectionZoneErase => 'Erase';

  @override
  String get detectionZoneAll => 'All';

  @override
  String get detectionZoneClear => 'Clear';

  @override
  String get detectionNoPicture => 'No picture right now';

  @override
  String get detectionSize => 'Object size';

  @override
  String get detectionSizeAny => 'Any size';

  @override
  String get detectionSizeCustom => 'Custom';

  @override
  String get detectionSizeHelper => 'Smaller or larger ones don\'t count';

  @override
  String get detectionSizeWidth => 'Width';

  @override
  String get detectionSizeHeight => 'Height';

  @override
  String detectionSizeRange(int min, int max) {
    return '$min to $max %';
  }

  @override
  String get detectionSizeReset => 'Any size';

  @override
  String get detectionPeriods => 'By time of day';

  @override
  String get detectionPeriodsHelper => 'Its own sensitivity at these times';

  @override
  String get detectionPeriodsOff => 'Off';

  @override
  String detectionPeriodsOn(int n) {
    return '$n on';
  }

  @override
  String detectionPeriodRange(String start, String end) {
    return '$start to $end';
  }

  @override
  String get detectionPeriodStart => 'Starts';

  @override
  String get detectionPeriodEnd => 'Ends';

  @override
  String get detectionSaved => 'Saved on the camera';

  @override
  String get detectionChanged => 'Changed elsewhere. Showing the latest';

  @override
  String get detectionMasks => 'Privacy masks';

  @override
  String get detectionMasksHint => 'Black out parts of the picture';

  @override
  String get detectionMasksUnsupported => 'No masks on this camera';

  @override
  String get detectionMasksOn => 'Masks on';

  @override
  String get detectionMasksHelper => 'Hidden in live video and recordings';

  @override
  String detectionMasksCount(int n, int max) {
    return '$n of $max areas';
  }

  @override
  String get detectionMasksAdd => 'Add area';

  @override
  String detectionMasksArea(int n) {
    return 'Area $n';
  }

  @override
  String get detectionMasksDragHint => 'Drag to move, corners to resize';

  @override
  String get detectionDiscardTitle => 'Discard changes?';

  @override
  String get detectionDiscard => 'Discard';

  @override
  String get detectionKeepEditing => 'Keep editing';

  @override
  String get detectionHubTitle => 'Motion zones';

  @override
  String get detectionHubHint => 'Where motion counts';

  @override
  String get detectionHubMasks => 'Privacy zones';

  @override
  String get detectionHubMasksHint => 'Hidden from pictures and alerts';

  @override
  String get detectionHubMasksOn => 'Zones on';

  @override
  String get detectionHubMasksHelper => 'Recordings still show these areas';

  @override
  String get detectionHubPixels => 'Every frame checked';

  @override
  String detectionHubPixelsCpu(String cpu) {
    return 'Every frame checked · $cpu % CPU';
  }

  @override
  String get detectionHubKeyframes => 'One picture checked every few seconds';

  @override
  String get detectionHubPositions => 'Placed by what the camera sees';

  @override
  String get detectionHubH265 => 'H.265 video can\'t be checked';

  @override
  String get detectionHubBattery => 'Battery cameras can\'t be checked';

  @override
  String get detectionHubOnDemand => 'This stream can\'t be checked';

  @override
  String get detectionHubNoStream => 'No stream to check';

  @override
  String get detectionHubNoDecoder => 'Video can\'t be checked here';

  @override
  String get detectionHubUpdate => 'Update your hub';

  @override
  String get detectionTuneTitle => 'Tune this camera';

  @override
  String get detectionTuneShort => 'Tune camera';

  @override
  String get detectionTuneHint => 'Fewer alerts you don\'t need';

  @override
  String detectionTuneStep(int n, int count) {
    return 'Step $n of $count';
  }

  @override
  String get detectionTuneNext => 'Next';

  @override
  String get detectionTuneSkip => 'Skip';

  @override
  String get detectionTuneKindsTitle => 'What matters here?';

  @override
  String get detectionTuneKindsHelper => 'Turn off what you don\'t need';

  @override
  String get detectionTuneAreaTitle => 'Where should it look?';

  @override
  String get detectionTuneAreaHelper => 'Choose what, then paint where';

  @override
  String get detectionTuneAreaEmpty => 'Paint some of the picture';

  @override
  String detectionTuneAreaNone(String kind) {
    return 'No area yet: $kind';
  }

  @override
  String detectionTuneAreaFailed(String kinds, String reason) {
    return '$kinds not saved. $reason';
  }

  @override
  String get detectionTuneSensitivityTitle => 'How sensitive?';

  @override
  String get detectionTuneSensitivityHelper => 'Lower means fewer alerts';

  @override
  String get detectionTuneDone => 'Camera tuned';

  @override
  String get detectionTuneUnchanged => 'Nothing changed';

  @override
  String get detectionTuneKindsAiHelper => 'Pick what Cloud AI describes';

  @override
  String get detectionTuneResult => 'Events a day';

  @override
  String detectionTuneResultValue(int before, int after) {
    final intl.NumberFormat beforeNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String beforeString = beforeNumberFormat.format(before);
    final intl.NumberFormat afterNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String afterString = afterNumberFormat.format(after);

    return '$beforeString before · $afterString now';
  }

  @override
  String detectionBusyTune(String camera) {
    return 'Tune $camera';
  }

  @override
  String detectionBusyEvents(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return '$countString events in 24 hours';
  }

  @override
  String get detectionBusyDismiss => 'Not now';

  @override
  String get displayTitle => 'Picture and video';

  @override
  String get displayHint => 'Resolution, image and overlay';

  @override
  String get displayGroupHd => 'HD stream';

  @override
  String get displayGroupSd => 'Standard stream';

  @override
  String get displayGroupPicture => 'Picture';

  @override
  String get displayGroupImage => 'Image';

  @override
  String get displayGroupOverlay => 'Overlay';

  @override
  String get displayHdResolution => 'HD resolution';

  @override
  String get displaySdResolution => 'Standard resolution';

  @override
  String get displayHdKeyframe => 'HD keyframes';

  @override
  String get displaySdKeyframe => 'Standard keyframes';

  @override
  String get displayBrightness => 'Brightness';

  @override
  String get displayContrast => 'Contrast';

  @override
  String get displaySaturation => 'Saturation';

  @override
  String get displaySharpness => 'Sharpness';

  @override
  String get displayHue => 'Hue';

  @override
  String get displayBacklightLevel => 'Backlight level';

  @override
  String get displayDynamicRangeLevel => 'Dynamic range level';

  @override
  String get displayGainMin => 'Lowest gain';

  @override
  String get displayGainMax => 'Highest gain';

  @override
  String get displayShutterMin => 'Lowest shutter';

  @override
  String get displayShutterMax => 'Highest shutter';

  @override
  String get displayConstantFrameRate => 'Steady frame rate';

  @override
  String displayResolution(String width, String height) {
    return '$width × $height';
  }

  @override
  String get displayResolutionConfirm => 'Change resolution?';

  @override
  String get displayResolutionConfirmHelper =>
      'Live video and recordings restart.';

  @override
  String get displayResolutionChange => 'Change';

  @override
  String get displayRecordingStopped => 'The picture changed · Saved';

  @override
  String get doorbellTitle => 'Someone\'s at the door';

  @override
  String get doorbellQuiet => 'Quiet hours: no sound';

  @override
  String get doorbellAnswer => 'Answer';

  @override
  String get doorbellDismiss => 'Dismiss';

  @override
  String get doorbellChannel => 'Doorbell';

  @override
  String get doorbellAlert => 'Doorbell';

  @override
  String get emailTitle => 'Email alerts';

  @override
  String get emailHint => 'Sent by the camera';

  @override
  String get emailHubHint => 'Sent by your hub';

  @override
  String get emailHubOwnerHint => 'Sent by your hub, set by the owner';

  @override
  String get emailServerFirst => 'Set a server first';

  @override
  String get emailHubSetupFirst => 'Needs a server, sender and recipient';

  @override
  String get emailNoDetections => 'This camera reports no detections';

  @override
  String get emailUnsupported => 'This camera can\'t send email';

  @override
  String get emailOwnerOnly => 'Only the owner changes these';

  @override
  String get emailOn => 'Send email';

  @override
  String get emailServerSection => 'Mail server';

  @override
  String get emailServer => 'Server';

  @override
  String get emailPort => 'Port';

  @override
  String get emailEncrypted => 'Encrypted';

  @override
  String get emailEncryptedHelper => 'TLS when the server offers it';

  @override
  String get emailSender => 'Sender';

  @override
  String get emailSenderName => 'Sender name';

  @override
  String get emailPassword => 'Password';

  @override
  String get emailPasswordSet => 'Set';

  @override
  String get emailPasswordNotSet => 'Not set';

  @override
  String get emailNotSet => 'Not set';

  @override
  String get emailMasked => 'The camera hides saved logins and addresses';

  @override
  String get emailSendTo => 'Send to';

  @override
  String emailRecipient(int n) {
    return 'Recipient $n';
  }

  @override
  String get emailAdd => 'Add';

  @override
  String get emailAddRecipient => 'Add recipient';

  @override
  String get emailAttach => 'Attach';

  @override
  String get emailAttachNone => 'Nothing';

  @override
  String get emailAttachPicture => 'Picture';

  @override
  String get emailAttachVideo => 'Video';

  @override
  String get emailEvery => 'At most every';

  @override
  String emailSeconds(int n) {
    return '$n s';
  }

  @override
  String emailMinutes(int n) {
    return '$n min';
  }

  @override
  String emailHours(int n) {
    return '$n h';
  }

  @override
  String get emailMailFor => 'Mail for';

  @override
  String get emailAlways => 'Always';

  @override
  String get emailNever => 'Never';

  @override
  String emailHoursAWeek(int n) {
    return '$n h a week';
  }

  @override
  String get emailTimer => 'Around the clock';

  @override
  String get emailTest => 'Send test';

  @override
  String get emailSaveToTest => 'Save first to send a test';

  @override
  String get emailTestSent => 'Test sent';

  @override
  String get emailTestUnreachable => 'The server didn\'t answer';

  @override
  String get emailTestLogin => 'The server refused the login';

  @override
  String get emailTestTls => 'Encryption didn\'t work';

  @override
  String get emailTestRefused => 'The server refused it';

  @override
  String get emailTestFailed => 'Test not sent';

  @override
  String get emailSaved => 'Saved';

  @override
  String get emailChanged => 'Changed elsewhere. Showing the latest';

  @override
  String get emailUnsaved => 'Discard changes?';

  @override
  String get emailDiscard => 'Discard';

  @override
  String get emailKeepEditing => 'Keep editing';

  @override
  String emailWeekTitle(String name) {
    return '$name hours';
  }

  @override
  String get emailWeekHelper => 'Tap or drag the hours';

  @override
  String get emailWeekAll => 'All';

  @override
  String get emailWeekClear => 'Clear';

  @override
  String get emailHubTitle => 'Email';

  @override
  String get emailHubSettingsHint => 'Alert emails from your hub';

  @override
  String get emailFrom => 'From';

  @override
  String get emailLogin => 'Login';

  @override
  String get emailLoginNone => 'None';

  @override
  String get emailSecurity => 'Security';

  @override
  String get emailSecurityTls => 'TLS';

  @override
  String get emailSecurityStarttls => 'STARTTLS';

  @override
  String get emailSecurityNone => 'None';

  @override
  String get emailSecurityNoneHelper =>
      'Unencrypted. Only for a server at home';

  @override
  String get emailPicture => 'Attach picture';

  @override
  String get emailPictureHelper => 'The event\'s picture, if there is one';

  @override
  String get emailCameras => 'Cameras';

  @override
  String get emailKindsOff => 'Off';

  @override
  String get emailAwayFootnote => 'Mail follows Away mode';

  @override
  String get emailOwnCamera => 'Mails by itself';

  @override
  String get emailLastSent => 'Last mail';

  @override
  String get emailLastFailed => 'Last mail failed';

  @override
  String get emailHubServer => 'Your hub\'s mail';

  @override
  String get emailHubServerNotSet => 'Set up first';

  @override
  String get emailHubServerOff => 'Off';

  @override
  String get emailForThisCamera => 'Mail from your hub';

  @override
  String get emailHubOnly => 'A hub mails for cameras that can\'t.';

  @override
  String get emailNeedsHubHint => 'Only cameras that mail by themselves';

  @override
  String get emailActivitySaved => 'Changed email alerts';

  @override
  String get emailInvalid => 'Check the address';

  @override
  String get eventsTitle => 'Events';

  @override
  String get eventsAll => 'All';

  @override
  String get eventsAllCameras => 'All cameras';

  @override
  String get eventsCameraTitle => 'Show events from';

  @override
  String get eventsEmptyTitle => 'All quiet';

  @override
  String get eventsEmptyHelper => 'Nothing happened here yet';

  @override
  String get eventsEnd => 'That\'s everything';

  @override
  String get eventsWatchLive => 'Watch live';

  @override
  String get eventsDelete => 'Delete';

  @override
  String get eventsDeleteTitle => 'Delete this event?';

  @override
  String get eventsPlayClip => 'Play clip';

  @override
  String get eventsKeepClip => 'Keep clip';

  @override
  String get eventsKeptForever => 'Never deleted';

  @override
  String eventsExpires(String date) {
    return 'Deleted on $date';
  }

  @override
  String get eventsClip => 'Event clip';

  @override
  String get eventsOpenClip => 'Open clip';

  @override
  String eventsWho(String what) {
    String _temp0 = intl.Intl.selectLogic(what, {
      'person': 'Someone',
      'visitor': 'A visitor',
      'pet': 'A pet',
      'vehicle': 'A car',
      'cry': 'Crying',
      'sound': 'A loud sound',
      'car': 'A car',
      'truck': 'A truck',
      'bus': 'A bus',
      'motorcycle': 'A motorcycle',
      'bicycle': 'A bicycle',
      'dog': 'A dog',
      'cat': 'A cat',
      'bird': 'A bird',
      'horse': 'A horse',
      'sheep': 'A sheep',
      'cow': 'A cow',
      'bear': 'A bear',
      'other': 'Movement',
    });
    return '$_temp0';
  }

  @override
  String eventsSaw(String what, String camera) {
    String _temp0 = intl.Intl.selectLogic(what, {
      'person': '$camera saw someone',
      'visitor': 'Someone rang $camera',
      'pet': '$camera saw a pet',
      'vehicle': '$camera saw a car',
      'cry': '$camera heard crying',
      'sound': '$camera heard a loud sound',
      'car': '$camera saw a car',
      'truck': '$camera saw a truck',
      'bus': '$camera saw a bus',
      'motorcycle': '$camera saw a motorcycle',
      'bicycle': '$camera saw a bicycle',
      'dog': '$camera saw a dog',
      'cat': '$camera saw a cat',
      'bird': '$camera saw a bird',
      'horse': '$camera saw a horse',
      'sheep': '$camera saw a sheep',
      'cow': '$camera saw a cow',
      'bear': '$camera saw a bear',
      'other': '$camera saw movement',
    });
    return '$_temp0';
  }

  @override
  String eventsSees(String what, String camera) {
    String _temp0 = intl.Intl.selectLogic(what, {
      'person': '$camera sees someone',
      'visitor': 'Someone is ringing $camera',
      'pet': '$camera sees a pet',
      'vehicle': '$camera sees a car',
      'cry': '$camera hears crying',
      'sound': '$camera hears a loud sound',
      'car': '$camera sees a car',
      'truck': '$camera sees a truck',
      'bus': '$camera sees a bus',
      'motorcycle': '$camera sees a motorcycle',
      'bicycle': '$camera sees a bicycle',
      'dog': '$camera sees a dog',
      'cat': '$camera sees a cat',
      'bird': '$camera sees a bird',
      'horse': '$camera sees a horse',
      'sheep': '$camera sees a sheep',
      'cow': '$camera sees a cow',
      'bear': '$camera sees a bear',
      'other': '$camera sees movement',
    });
    return '$_temp0';
  }

  @override
  String get ftpTitle => 'FTP upload';

  @override
  String get ftpHint => 'To your own server';

  @override
  String get ftpUnsupported => 'No FTP on this camera';

  @override
  String get ftpOn => 'Upload';

  @override
  String get ftpServerSection => 'FTP server';

  @override
  String get ftpMasked => 'The camera hides the saved login';

  @override
  String get ftpFiles => 'Files';

  @override
  String get ftpSecurity => 'Security';

  @override
  String get ftpSecurityFtps => 'FTPS';

  @override
  String get ftpSecurityFtp => 'FTP';

  @override
  String get ftpPlainHelper => 'FTP sends the password unencrypted';

  @override
  String get ftpTransfer => 'Transfer';

  @override
  String get ftpTransferAuto => 'Auto';

  @override
  String get ftpTransferPassive => 'Passive';

  @override
  String get ftpTransferActive => 'Active';

  @override
  String get ftpUser => 'User';

  @override
  String get ftpAnonymous => 'Anonymous login';

  @override
  String get ftpFolder => 'Folder';

  @override
  String get ftpFolderTop => 'Top folder';

  @override
  String get ftpUploadSection => 'What to upload';

  @override
  String get ftpContentVideo => 'Video';

  @override
  String get ftpContentPictures => 'Pictures';

  @override
  String get ftpContentBoth => 'Both';

  @override
  String get ftpQuality => 'Quality';

  @override
  String get ftpQualityHd => 'HD';

  @override
  String get ftpQualitySd => 'Standard';

  @override
  String get ftpPictureEvery => 'A picture every';

  @override
  String get ftpUploadFor => 'Upload for';

  @override
  String get ftpCloudRecording => 'Cloud recording uses this upload';

  @override
  String get ftpCloudRecordingHelper => 'End its plan to use your own server';

  @override
  String get ftpInUse => 'Cloud recording uses the camera\'s FTP';

  @override
  String get ftpTestSent => 'Test file sent';

  @override
  String get ftpReplaceTitle => 'Replace your FTP upload?';

  @override
  String get ftpReplaceHelper => 'Cloud recording needs the camera\'s FTP';

  @override
  String get ftpReplace => 'Replace';

  @override
  String get ftpReplaces => 'Replaces your FTP upload';

  @override
  String historyStorageFreePhone(String size) {
    return '$size free on this phone';
  }

  @override
  String get historyTitle => 'History';

  @override
  String get historyAll => 'Recent';

  @override
  String get historySaved => 'Saved';

  @override
  String get historyTimeline => 'Day';

  @override
  String get historyRecording => 'Recording';

  @override
  String get historyManualRecording => 'Manual recording';

  @override
  String get historyContinuous => '24/7 video';

  @override
  String get historySavedEmpty => 'Nothing saved yet';

  @override
  String get historySavedEmptyHelper => 'Save a clip to keep it forever';

  @override
  String get historyQuietTitle => 'All quiet so far';

  @override
  String get historyQuietHelper => 'Alerts and clips show up here';

  @override
  String get historyQuietAction => 'Watch live';

  @override
  String historyStorageSaved(int count, String size) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count saved clips · $size',
      one: '1 saved clip · $size',
      zero: 'No saved clips',
    );
    return '$_temp0';
  }

  @override
  String historyStorageFree(String size) {
    return '$size free on the hub';
  }

  @override
  String historyStorageRule(int days) {
    return 'Saved clips stay. Others go after $days days';
  }

  @override
  String get historyPlay => 'Play';

  @override
  String get historyPause => 'Pause';

  @override
  String get historyReplay => 'Replay';

  @override
  String historySpeed(int speed) {
    return '$speed×';
  }

  @override
  String historyPosition(String position, String length) {
    return '$position of $length';
  }

  @override
  String get historyLoading => 'Getting the clip';

  @override
  String get historySave => 'Save';

  @override
  String get historyRename => 'Rename';

  @override
  String get historyRenameTitle => 'Name this clip';

  @override
  String get historyRenameLabel => 'Name';

  @override
  String get historyTrim => 'Trim';

  @override
  String get historyTrimTitle => 'Trim clip';

  @override
  String get historyTrimHelper => 'Cuts snap to about 1 s';

  @override
  String get historyTrimStart => 'Start';

  @override
  String get historyTrimEnd => 'End';

  @override
  String historyTrimRange(String start, String end) {
    return '$start to $end';
  }

  @override
  String get historyPreview => 'Preview';

  @override
  String get historySaveAsNew => 'Save as new';

  @override
  String get historyReplace => 'Replace';

  @override
  String get historyShare => 'Share';

  @override
  String get historyDelete => 'Delete';

  @override
  String get historyDeleteTitle => 'Delete this clip?';

  @override
  String get historyDeleteHelper => 'Its events keep their pictures';

  @override
  String get historySavedToast => 'Saved. Kept forever';

  @override
  String get historyUnsavedToast => 'Removed from Saved';

  @override
  String get historyRenamedToast => 'Renamed';

  @override
  String historyTrimmedNew(String length) {
    return 'New clip · $length';
  }

  @override
  String historyTrimmedReplace(String length) {
    return 'Trimmed to $length';
  }

  @override
  String get historyDeletedToast => 'Clip deleted';

  @override
  String get historyOpen => 'Open';

  @override
  String get historyCamera => 'Camera';

  @override
  String get historyLength => 'Length';

  @override
  String get historySize => 'Size';

  @override
  String get historyKeeps => 'Keeps';

  @override
  String get historySearchHint => 'Search events';

  @override
  String get historySearchClear => 'Clear';

  @override
  String get historySearchNone => 'Nothing found';

  @override
  String get historySearchNoneHint => 'Try other words';

  @override
  String get historySearchByWords => 'Smart search finds more';

  @override
  String get historySearchByPictures => 'Found by what they show';

  @override
  String get homekitTitle => 'Enter its setup code';

  @override
  String get homekitHelper => 'Remove it from Apple Home first';

  @override
  String get homekitInAppleHome => 'Remove it from Apple Home first';

  @override
  String get homekitScanHelper => 'Point at the code on its label';

  @override
  String get homekitTypeInstead => 'Type the code below instead';

  @override
  String get homekitCode => 'Setup code';

  @override
  String get homekitCodeHint => '123-45-678';

  @override
  String get homekitPair => 'Pair';

  @override
  String get homekitWrongCode => 'Wrong setup code';

  @override
  String get homekitBadCode => 'Not a setup code';

  @override
  String get homekitBrand => 'HomeKit';

  @override
  String get homesNoticeChannel => 'Hub notices';

  @override
  String get homesNoticeRejoined => 'Owner rejoined';

  @override
  String get homesNoticeMemberRejoined => 'Back on a new phone';

  @override
  String get homesNoticeOther => 'Hub notice';

  @override
  String get homesTitle => 'Your homes';

  @override
  String get homesOnPhone => 'On this device';

  @override
  String get homesNotOnPhone => 'Not on this device';

  @override
  String get homesRejoin => 'Rejoin';

  @override
  String get homesNotHome => 'Connect to home Wi-Fi';

  @override
  String get homesEmpty => 'No linked homes yet.';

  @override
  String get homesFailed => 'Couldn\'t load your homes.';

  @override
  String get homesRejoined => 'You\'re back as owner';

  @override
  String get homesRejoinedMember => 'You\'re back';

  @override
  String get homesEmptyHelper => 'Ask the owner for an invite.';

  @override
  String get homesScanInvite => 'Scan invite';

  @override
  String get homesNone => 'This account has no home yet.';

  @override
  String get homesNearby => 'On this Wi-Fi';

  @override
  String get homesNearbyLooking => 'Looking for your home';

  @override
  String get homesNearbyNothing => 'No home found here';

  @override
  String get homesNearbyNothingHelper => 'Connect to home Wi-Fi, then retry.';

  @override
  String get homesNearbyLocalNetwork => 'Already on it? Turn on Local Network.';

  @override
  String get homesNearbyClosed => 'Only an invite works here';

  @override
  String get homesAskWaiting => 'Waiting for the owner';

  @override
  String get homesAskWaitingHelper =>
      'They approve in Settings, Account, Requests.';

  @override
  String homesAskJoining(String home) {
    return 'Joining $home';
  }

  @override
  String get homesAskApproved => 'The owner said yes';

  @override
  String get homesAskApprovedHelper => 'The hub didn\'t answer. Try again.';

  @override
  String get homesFirstTitle => 'Want to sign in?';

  @override
  String get homesFirstHelper => 'Optional. Finds homes you already have.';

  @override
  String get homesFirstHelperPaired =>
      'Optional. Gets you back on a new phone.';

  @override
  String get homesFirstNotNow => 'Not now';

  @override
  String get homesRequests => 'Requests';

  @override
  String homesRequestsWaiting(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count waiting',
      one: '1 waiting',
    );
    return '$_temp0';
  }

  @override
  String get homesRestore => 'Restore';

  @override
  String get homesRestoreTitle => 'Restore your homes';

  @override
  String get homesRestoreHelper => 'Sign in to find your hubs.';

  @override
  String get homesRestoreAtHome => 'Rejoin works on home Wi-Fi.';

  @override
  String homesSignedInAs(String who) {
    return 'Signed in as $who';
  }

  @override
  String get homesSwitchAccount => 'Switch account';

  @override
  String get homesAccount => 'Account';

  @override
  String get homesNotLinked => 'Not linked';

  @override
  String get homesLinkTitle => 'Link to your account?';

  @override
  String get homesLinkHelper => 'Rejoin from home after a reinstall.';

  @override
  String get homesLink => 'Link';

  @override
  String get homesLinked => 'Hub linked';

  @override
  String get homesUnlinkTitle => 'Unlink this hub?';

  @override
  String get homesUnlinkHelper => 'Rejoining from home stops working.';

  @override
  String get homesUnlink => 'Unlink';

  @override
  String get homesUnlinked => 'Hub unlinked';

  @override
  String get homesSignInFirst => 'Sign in first';

  @override
  String get homesSignIn => 'Sign in';

  @override
  String get homesHubLinkChecking => 'Checking your hub';

  @override
  String get homesHubLinkTitle => 'Link this hub?';

  @override
  String get homesHubLinkTitlePhone => 'Link this phone?';

  @override
  String get homesHubLinkHelper => 'Your plan then covers its cameras.';

  @override
  String get homesHubLinkYours => 'Your account';

  @override
  String get homesHubLinkTheirs => 'Linked now';

  @override
  String get homesHubLinkOther => 'Linked to another account';

  @override
  String get homesHubLinkOtherHelper => 'Moving it ends that link.';

  @override
  String get homesHubLinkMove => 'Move here';

  @override
  String get homesHubLinkNotOwner => 'Only the owner can link';

  @override
  String get homesHubLinkNotOwnerHelper => 'Ask them to open this page.';

  @override
  String get homesHubLinkSignedOut => 'Sign in to link';

  @override
  String get homesHubLinkSignedOutHelper => 'Plans belong to your account.';

  @override
  String get homesHubLinkNoCloud => 'This hub avoids the cloud';

  @override
  String get homesHubLinkNoCloudHelper => 'Start it without --no-cloud first.';

  @override
  String get homesHubLinkCloudOffline => 'Can\'t reach Camstead';

  @override
  String get homesHubLinkCloudOfflineHelper =>
      'Check your internet, then retry.';

  @override
  String get homesHubLinkOffline => 'The hub isn\'t answering';

  @override
  String get homesHubLinkOfflineHelper => 'Check that it\'s on, then retry.';

  @override
  String get homesHubLinkOfflinePhone => 'Something didn\'t answer';

  @override
  String get homesHubLinkOfflineHelperPhone => 'Retry in a moment.';

  @override
  String get homesHubLinkNotNow => 'Not now';

  @override
  String get homesHubLinkCard => 'Hub not linked yet';

  @override
  String get homesHubLinkCardPhone => 'This phone isn\'t linked';

  @override
  String get homesHubLinkCardHelper => 'Cloud plans need the link.';

  @override
  String get homesLinkFirst => 'Link the hub first';

  @override
  String get homesNeedsPlus => 'Needs Plus';

  @override
  String get homesGetPlus => 'Get Plus';

  @override
  String get homesBackup => 'Backup';

  @override
  String get homesBackupSwitch => 'Back up to cloud';

  @override
  String get homesBackupHelper => 'Encrypted. Only your code opens it.';

  @override
  String homesBackupLast(String when) {
    return 'Last backup $when';
  }

  @override
  String get homesBackupNever => 'No backup yet';

  @override
  String get homesBackupTooLarge => 'Too large to back up';

  @override
  String get homesBackUp => 'Back up';

  @override
  String get homesBackedUp => 'Backed up';

  @override
  String get homesBackupOn => 'Backups on';

  @override
  String get homesBackupOff => 'Backups off';

  @override
  String get homesBackupOffTitle => 'Turn off backup?';

  @override
  String get homesBackupOffHelper => 'Choose what happens to the cloud copy.';

  @override
  String get homesCopyDelete => 'Delete copy';

  @override
  String get homesCopyKeep => 'Keep copy';

  @override
  String get homesCopy => 'Cloud copy';

  @override
  String get homesCopyDeleteShort => 'Delete';

  @override
  String get homesCopyTitle => 'Delete cloud copy?';

  @override
  String get homesCopyHelper => 'You can\'t restore from it any more.';

  @override
  String get homesCopyDeleted => 'Cloud copy deleted';

  @override
  String get homesCopyNone => 'No copy in this account';

  @override
  String get homesRecoveryCode => 'Recovery code';

  @override
  String get homesCodeTitle => 'Save your recovery code';

  @override
  String get homesCodeHelper => 'Only this code opens your backups.';

  @override
  String get homesCodeCopy => 'Copy';

  @override
  String get homesCodeCopied => 'Code copied';

  @override
  String get homesCodeSaved => 'Saved it';

  @override
  String get homesRestoreSection => 'Restore a backup';

  @override
  String get homesRestoreFresh => 'Only on a hub with no cameras.';

  @override
  String get homesFindBackups => 'Find backups';

  @override
  String get homesNoBackups => 'No backups yet.';

  @override
  String homesBackupCameras(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras',
      one: '1 camera',
    );
    return '$_temp0';
  }

  @override
  String homesRestorableUntil(String date) {
    return 'Until $date';
  }

  @override
  String homesRestoreSheet(String hub) {
    return 'Restore $hub?';
  }

  @override
  String get homesRestoreSheetHelper => 'This hub restarts as the old one.';

  @override
  String get homesCodeLabel => 'Recovery code';

  @override
  String get homesRestoreAction => 'Restore';

  @override
  String get homesRestored => 'Hub restored';

  @override
  String get homesClaimTitle => 'Belongs to another home';

  @override
  String get homesClaimHelper => 'Ask its owner, or reset it.';

  @override
  String get homesAskOwner => 'Ask owner';

  @override
  String get homesTakeOver => 'Take over';

  @override
  String get homesRequestSent => 'Request sent';

  @override
  String get homesTakeOverTitle => 'Reset the camera first';

  @override
  String get homesTakeOverStep1 => 'Hold its reset button until it restarts.';

  @override
  String get homesTakeOverStep2 => 'Then add it again here.';

  @override
  String get homesPasswordIfSet => 'Password, if you set one';

  @override
  String get homesAddAgain => 'Add again';

  @override
  String get homesRequestsTitle => 'Requests';

  @override
  String get homesIncoming => 'Asking to join';

  @override
  String get homesOutgoing => 'Your requests';

  @override
  String get homesNoRequests => 'No requests.';

  @override
  String get homesApprove => 'Approve';

  @override
  String get homesDeny => 'Deny';

  @override
  String get homesJoin => 'Join';

  @override
  String get homesStatePending => 'Waiting';

  @override
  String get homesStateApproved => 'Approved';

  @override
  String get homesStateDenied => 'Denied';

  @override
  String get homesStateExpired => 'Expired';

  @override
  String homesApproveTitle(String name) {
    return 'Approve $name?';
  }

  @override
  String homesApproveHelper(String camera) {
    return 'They see $camera only.';
  }

  @override
  String get homesApproved => 'Invite sent';

  @override
  String get homesDenied => 'Request denied';

  @override
  String get homesJoined => 'Joined';

  @override
  String get homesApproveElsewhere => 'Approve from the owner\'s device';

  @override
  String get homesHistory => 'Alert history';

  @override
  String get homesHistoryEmpty => 'No alerts yet';

  @override
  String homesHistoryKept(int days) {
    String _temp0 = intl.Intl.pluralLogic(
      days,
      locale: localeName,
      other: 'Kept $days days',
      one: 'Kept for a day',
    );
    return '$_temp0';
  }

  @override
  String get homesHistoryOff => 'New alerts aren\'t kept.';

  @override
  String homesHistoryPlusKeeps(int days) {
    return 'Plus keeps $days days';
  }

  @override
  String get homesMore => 'Load more';

  @override
  String get homesSync => 'Sync settings';

  @override
  String get homesSyncHelper => 'Appearance on all your devices';

  @override
  String get hubRecordingTitle => 'Record to the hub';

  @override
  String get hubRecordingTitlePhone => 'Record to this phone';

  @override
  String get hubRecordingPhoneNote => 'Records only while Camstead is open';

  @override
  String get hubRecordingSettingsHint => 'Events, 24/7 or a schedule';

  @override
  String get hubRecordingRecord => 'Record';

  @override
  String get hubRecordingOff => 'Off';

  @override
  String get hubRecordingEvents => 'Events';

  @override
  String get hubRecordingAllDay => '24/7';

  @override
  String get hubRecordingSchedule => 'Schedule';

  @override
  String get hubRecordingOffHint => 'No video. Events keep their pictures';

  @override
  String get hubRecordingEventsHint => 'A clip for each event';

  @override
  String get hubRecordingAllDayHint => 'Every minute, plus event clips';

  @override
  String get hubRecordingScheduleHint => 'Every minute while it\'s on';

  @override
  String get hubRecordingBattery => 'Battery cameras record events only';

  @override
  String get hubRecordingWhen => 'When';

  @override
  String get hubRecordingVideo => 'Video';

  @override
  String get hubRecordingSingleStream => 'Records HD while someone watches HD';

  @override
  String get hubRecordingKeep => 'Keep for';

  @override
  String hubRecordingDays(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count days',
      one: '1 day',
    );
    return '$_temp0';
  }

  @override
  String get hubRecordingStatusOff => 'Recording is off';

  @override
  String get hubRecordingStatusEvents => 'Recording events';

  @override
  String get hubRecordingStatusCapturing => 'Recording now';

  @override
  String get hubRecordingStatusIdle => 'Waiting for the schedule';

  @override
  String hubRecordingSince(String time) {
    return 'Since $time';
  }

  @override
  String hubRecordingStored(int count, String size) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$countString minutes kept',
      one: '1 minute kept',
    );
    return '$_temp0 · $size';
  }

  @override
  String get hubRecordingNoVideo => 'No video from the camera';

  @override
  String get hubRecordingPrivacy => 'Privacy mode';

  @override
  String get hubRecordingDiskFull => 'Disk full';

  @override
  String get hubRecordingHubPaused => 'Hub not running';

  @override
  String get hubRecordingAppPaused => 'App not running';

  @override
  String get hubSetupTitle => 'Set up a hub';

  @override
  String get hubSetupIntro => 'Watch your cameras from anywhere';

  @override
  String get hubSetupComputer => 'On a computer';

  @override
  String get hubSetupComputerHelper => 'Mac, Windows or Linux, always on';

  @override
  String get hubSetupThisPhone => 'Use this phone';

  @override
  String get hubSetupThisPhoneHelper => 'Kept plugged in at home, as the hub';

  @override
  String get hubSetupRunning => 'It\'s running';

  @override
  String get hubSetupStepOpen => 'Open the page on a computer at home';

  @override
  String get hubSetupStepFollow => 'Follow its steps to start the hub';

  @override
  String get hubSetupStepPair => 'Pair with the code it shows';

  @override
  String get hubSetupEmailMe => 'Email me';

  @override
  String hubSetupEmailTo(String email) {
    return 'Sends it to $email';
  }

  @override
  String get hubSetupEmailDraft => 'Opens an email to send yourself';

  @override
  String get hubSetupCopy => 'Copy';

  @override
  String get hubSetupCopied => 'Link copied';

  @override
  String hubSetupSent(String email) {
    return 'Sent to $email';
  }

  @override
  String get hubSetupLimited => 'Sent enough for today';

  @override
  String get hubSetupMailSubject => 'Set up your Camstead hub';

  @override
  String hubSetupMailBody(String link) {
    return 'Your hub, on a computer at home\n\n1. On a computer that stays on at home, open $link\n2. Follow the steps for your Mac, Windows PC or Linux.\n3. Start the hub. It shows a QR code.\n4. In the Camstead app, tap Pair hub and scan the code.\n\nAn old Android phone can be the hub too. The page shows how.';
  }

  @override
  String get hubSetupIntroPhone => 'Alerts and recording with Camstead closed';

  @override
  String get hubSetupStepPick => 'Pick what stays home';

  @override
  String get hubSetupStepGet => 'Get Camstead on it';

  @override
  String get hubSetupStepMake => 'Make it the hub';

  @override
  String get hubSetupStepScan => 'Scan its code';

  @override
  String get hubSetupStepPairLink => 'Pair with it';

  @override
  String get hubSetupPi => 'A Raspberry Pi';

  @override
  String get hubSetupPiHelper => 'Or any Linux server';

  @override
  String get hubSetupGetComputer => 'Download Camstead on that computer';

  @override
  String get hubSetupGetAndroid => 'Install Camstead on that phone';

  @override
  String get hubSetupGetPi => 'Install the hub with Docker';

  @override
  String get hubSetupSendLink => 'Send link';

  @override
  String hubSetupShareText(String link) {
    return 'Set up your Camstead hub: $link';
  }

  @override
  String get hubSetupMakeComputer => 'Open Camstead and tap Get started';

  @override
  String get hubSetupMakeAndroid => 'Get started, then Use as hub in Settings';

  @override
  String get hubSetupMakePi => 'Start it as the page shows';

  @override
  String get hubSetupScanComputer => 'Find Pair a phone in its Settings';

  @override
  String get hubSetupScanAndroid => 'Find Invite in its Hub settings';

  @override
  String get hubSetupScanPi => 'It prints a code when it starts';

  @override
  String get hubSetupMoveNext => 'Then your cameras move to it';

  @override
  String get hubSetupScan => 'Scan code';

  @override
  String get ivideonRtspNote => 'Works on your Wi-Fi without the app\'s cloud';

  @override
  String get lightTitle => 'Floodlight';

  @override
  String get lightHint => 'Brightness and when it turns on';

  @override
  String get lightUnsupported => 'This camera has no floodlight';

  @override
  String get lightBrightness => 'Brightness';

  @override
  String lightPercent(int n) {
    return '$n %';
  }

  @override
  String get lightTurnsOn => 'Turns on';

  @override
  String get lightModeOff => 'Only by hand';

  @override
  String get lightModeMotion => 'Motion at night';

  @override
  String get lightModeNight => 'With night vision';

  @override
  String get lightModeSchedule => 'On a schedule';

  @override
  String get lightModeOther => 'Set in another app';

  @override
  String get lightFrom => 'From';

  @override
  String get lightUntil => 'Until';

  @override
  String get lightTriggers => 'When it sees';

  @override
  String get lightStaysOn => 'Stays on';

  @override
  String lightSeconds(int n) {
    return '$n s';
  }

  @override
  String lightMinutes(int n) {
    return '$n min';
  }

  @override
  String get lightSaved => 'Saved';

  @override
  String get lightChanged => 'Changed elsewhere. Showing the latest';

  @override
  String get liveCodecUnsupported => 'Can\'t play this video';

  @override
  String get liveCodecUnsupportedHelper => 'Switch the camera\'s format';

  @override
  String get liveCodecGrid => 'Can\'t play H.265';

  @override
  String get liveRelayWarning => 'Relay data 80% used';

  @override
  String get liveRelayHd => 'HD uses relay data faster';

  @override
  String get liveReconnecting => 'Reconnecting…';

  @override
  String get liveRelayBack => 'Relay added. Back within a minute';

  @override
  String liveRelayResets(String date) {
    return 'Live video resumes $date';
  }

  @override
  String get liveBadge => 'LIVE';

  @override
  String get liveHd => 'HD';

  @override
  String get liveSwitchHd => 'Switch to HD';

  @override
  String get liveSwitchSd => 'Switch to standard';

  @override
  String get liveStatusSd => 'Live · Standard';

  @override
  String get liveStatusHd => 'Live · HD';

  @override
  String get liveConnecting => 'Connecting';

  @override
  String get liveConnectingAway => 'Connecting away from home';

  @override
  String get liveFullscreen => 'Full screen';

  @override
  String get liveExitFullscreen => 'Exit full screen';

  @override
  String get livePtz => 'Move camera';

  @override
  String get livePtzHelper => 'Drag to look around';

  @override
  String get liveSnapshot => 'Snapshot';

  @override
  String get liveSiren => 'Siren';

  @override
  String get liveSirenHint => 'Hold to sound';

  @override
  String get livePrivacy => 'Privacy mode';

  @override
  String get livePrivacyHint => 'Pauses video and alerts';

  @override
  String get livePrivacyOn => 'Privacy on';

  @override
  String get livePrivacyAsleep => 'Camera is asleep';

  @override
  String get livePrivacyTurnOff => 'Turn off';

  @override
  String get liveLight => 'Floodlight';

  @override
  String get liveLightHint => 'Lights up the scene';

  @override
  String liveLightBrightness(int percent) {
    return 'Brightness $percent%';
  }

  @override
  String get liveSirenOn => 'Siren on for 10 s';

  @override
  String get liveSirenStop => 'Stop';

  @override
  String get liveSirenOff => 'Siren off';

  @override
  String get liveHdFailed => 'HD isn\'t available now';

  @override
  String get liveRecent => 'Recent';

  @override
  String get liveSeeAll => 'See all';

  @override
  String get liveNoEvents => 'No events yet';

  @override
  String get liveMute => 'Mute';

  @override
  String get liveUnmute => 'Sound';

  @override
  String get liveTalk => 'Talk';

  @override
  String get liveStopTalk => 'Stop talking';

  @override
  String get liveAnswerNoTalk => 'Talk isn\'t available here';

  @override
  String get liveNoSound => 'No sound on this computer';

  @override
  String get liveMicSettings => 'Settings';

  @override
  String get liveRecord => 'Record';

  @override
  String get liveOpenRecording => 'Open';

  @override
  String get liveRecordStop => 'Stop recording';

  @override
  String get liveRecordCancel => 'Cancel';

  @override
  String get liveRecordStarting => 'Starting…';

  @override
  String get liveRecordWaiting => 'Waiting for video';

  @override
  String get liveRecordingSaved => 'Saved to History';

  @override
  String liveRecordHint(int minutes) {
    return 'Silent video · Up to $minutes min';
  }

  @override
  String liveRecordingTime(String time) {
    return 'Recording · $time';
  }

  @override
  String get liveTileDetection => 'Detection';

  @override
  String get liveTileSiren => 'Siren';

  @override
  String get liveTileRecording => 'Hub recording';

  @override
  String get liveTileRecordingPhone => 'Phone recording';

  @override
  String get liveTileRecordingComputer => 'Computer recording';

  @override
  String get liveTileCloud => 'Cloud recording';

  @override
  String get liveTileAlerts => 'Alerts';

  @override
  String liveTileAlertsUntil(String time) {
    return 'Until $time';
  }

  @override
  String get liveTileControls => 'Controls';

  @override
  String get liveShare => 'Share';

  @override
  String get liveShareHint => 'Invite someone to this camera';

  @override
  String get liveSettings => 'All settings';

  @override
  String get liveSettingsHint => 'Name, groups, alerts and more';

  @override
  String get liveSheetMore => 'More settings';

  @override
  String get liveAlertsFromCamera => 'Alerts from this camera';

  @override
  String get liveCloudNone => 'No plan for this camera';

  @override
  String get liveCloudChoose => 'Choose a plan';

  @override
  String get liveCloudChange => 'Change plan';

  @override
  String liveCloudKeeps(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count days',
      one: '1 day',
    );
    return 'Clips kept $_temp0';
  }

  @override
  String liveIsLive(String camera) {
    return '$camera is live';
  }

  @override
  String get liveGridTitle => 'Live grid';

  @override
  String liveGridCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras · Sound off',
      one: '1 camera · Sound off',
    );
    return '$_temp0';
  }

  @override
  String get liveGridPick => 'Pick cameras';

  @override
  String get liveGridPickTitle => 'Grid cameras';

  @override
  String liveGridPickHelper(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Up to $count cameras',
      one: 'Up to 1 camera',
    );
    return '$_temp0';
  }

  @override
  String get liveGridInGrid => 'In the grid';

  @override
  String get liveGridOthers => 'Other cameras';

  @override
  String get liveGridMove => 'Drag to move';

  @override
  String get liveGridEmpty => 'No cameras yet';

  @override
  String get liveGridHint => 'Tap a camera to open it';

  @override
  String get liveGridLive => 'Live';

  @override
  String get liveGridOffline => 'Offline';

  @override
  String get liveGridNoVideo => 'No video';

  @override
  String get liveGridLiveOff => 'Live view off';

  @override
  String get liveGridNotShared => 'Not shared';

  @override
  String get liveGridRelayLimit => 'Relay limit';

  @override
  String get liveGridHeld => 'Paused';

  @override
  String get liveGridRelayTitle => 'Uses relay data';

  @override
  String get liveGridRelayHelper => 'Each camera adds to it';

  @override
  String get liveGridRelayAll => 'Play all';

  @override
  String get localAiTitle => 'AI on this hub';

  @override
  String get localAiTitlePhone => 'AI on this phone';

  @override
  String get localAiTitleComputer => 'AI on this computer';

  @override
  String get localAiRowHint => 'Free, nothing leaves home';

  @override
  String get localAiNotice => 'Runs on the hub, nothing leaves home';

  @override
  String get localAiNoticePhone => 'Runs on this phone, nothing leaves it';

  @override
  String get localAiNoticeComputer =>
      'Runs on this computer, nothing leaves it';

  @override
  String get localAiOwnerOnly => 'Only the owner can change this';

  @override
  String get localAiDetection => 'People, vehicles, pets';

  @override
  String get localAiDetectionHint => 'Works on any camera';

  @override
  String get localAiSearch => 'Smart search';

  @override
  String get localAiSearchHint => 'Find events by what they show';

  @override
  String get localAiCaptions => 'Captions';

  @override
  String get localAiCaptionsHint => 'A line about each event';

  @override
  String localAiSize(String size) {
    return '$size download';
  }

  @override
  String localAiDownloading(int percent) {
    return 'Downloading $percent%';
  }

  @override
  String get localAiReady => 'Ready';

  @override
  String get localAiFailed => 'Download failed';

  @override
  String get localAiNeedsBiggerHub => 'Needs a bigger hub';

  @override
  String get localAiThisHub => 'This hub';

  @override
  String get localAiTierDesktop => 'A computer';

  @override
  String get localAiTierSmall => 'A small computer';

  @override
  String get localAiTierPhone => 'A phone';

  @override
  String get localAiTierOff => 'Too little memory';

  @override
  String localAiMachine(int cores, String memory) {
    return '$cores cores · $memory';
  }

  @override
  String localAiLooked(int count) {
    return '$count pictures checked';
  }

  @override
  String localAiOff(String name) {
    return '$name is off';
  }

  @override
  String get localAiOffHint => 'It needs 1.5 GB of memory';

  @override
  String get localAiCameraTitle => 'Hub AI';

  @override
  String get localAiCameraRowHint => 'People, vehicles and pets';

  @override
  String get localAiCameraSwitch => 'Use hub AI';

  @override
  String get localAiCameraSwitchHint => 'The hub looks at this camera';

  @override
  String localAiCameraNote(String name) {
    return 'Works while $name is on';
  }

  @override
  String get localAiCameraUpdateHub => 'Update your hub first';

  @override
  String get localAiCameraSaved => 'Saved';

  @override
  String localAiActivityTaskOn(String task) {
    return 'Turned on $task';
  }

  @override
  String localAiActivityTaskOff(String task) {
    return 'Turned off $task';
  }

  @override
  String localAiActivityCameraOn(String subject) {
    return 'Hub AI on for $subject';
  }

  @override
  String localAiActivityCameraOff(String subject) {
    return 'Hub AI off for $subject';
  }

  @override
  String get localAiDescribeTitle => 'Cloud AI describes';

  @override
  String get localAiDescribeEverything => 'Everything';

  @override
  String get localAiDescribeVehicles => 'People, pets and vehicles';

  @override
  String get localAiDescribePeople => 'People and pets';

  @override
  String get localAiDescribeNote => 'Rings and packages always count';

  @override
  String get lockOfferTitle => 'Lock Camstead?';

  @override
  String get lockOfferHelper => 'A PIN keeps your cameras private';

  @override
  String lockOfferHelperBiometric(String method) {
    return '$method or a PIN keeps your cameras private';
  }

  @override
  String get lockOfferOn => 'Turn on';

  @override
  String get lockOfferLater => 'Not now';

  @override
  String get lockOfferSettings => 'Change it any time in Settings';

  @override
  String get lockTitle => 'App lock';

  @override
  String get lockUnlockSection => 'Unlock';

  @override
  String get lockMethod => 'Unlock with';

  @override
  String get lockMethodPin => 'PIN';

  @override
  String get lockMethodPattern => 'Pattern';

  @override
  String get lockChangePin => 'Change PIN';

  @override
  String get lockChangePattern => 'Change pattern';

  @override
  String get lockUseFaceId => 'Use Face ID';

  @override
  String get lockUseTouchId => 'Use Touch ID';

  @override
  String get lockUseFingerprint => 'Use fingerprint';

  @override
  String get lockUseFace => 'Use face unlock';

  @override
  String get lockUseBiometrics => 'Use biometrics';

  @override
  String get lockUseWindowsHello => 'Use Windows Hello';

  @override
  String get lockAfter => 'Lock after';

  @override
  String get lockAfterImmediately => 'Immediately';

  @override
  String lockAfterMinutes(int n) {
    String _temp0 = intl.Intl.pluralLogic(
      n,
      locale: localeName,
      other: '$n minutes',
      one: '1 minute',
    );
    return '$_temp0';
  }

  @override
  String get lockAfterHour => '1 hour';

  @override
  String get lockPrivacySection => 'Privacy';

  @override
  String get lockHideInSwitcher => 'Hide in app switcher';

  @override
  String get lockHidePictures => 'Hide pictures on the lock screen';

  @override
  String get lockSecureFootnote =>
      'Hiding also blocks screenshots of Camstead.';

  @override
  String get lockOffFootnote => 'Locks Camstead on this device only.';

  @override
  String get lockForgotFootnote => 'If you forget it, you\'ll start over.';

  @override
  String get lockEnterPin => 'Enter your PIN';

  @override
  String get lockDrawPattern => 'Draw your pattern';

  @override
  String get lockEnterCurrentPin => 'Enter current PIN';

  @override
  String get lockDrawCurrentPattern => 'Draw current pattern';

  @override
  String get lockChoosePin => 'Choose a PIN';

  @override
  String get lockConfirmPin => 'Confirm your PIN';

  @override
  String get lockChoosePattern => 'Draw a pattern';

  @override
  String get lockConfirmPattern => 'Draw it again';

  @override
  String get lockPinHint => '4 to 6 digits';

  @override
  String get lockPatternHint => 'Join at least 4 dots';

  @override
  String get lockMismatch => 'Didn\'t match. Try again.';

  @override
  String get lockWrongPin => 'Wrong PIN';

  @override
  String get lockWrongPattern => 'Wrong pattern';

  @override
  String lockTryAgainIn(String time) {
    return 'Try again in $time';
  }

  @override
  String get lockNext => 'Next';

  @override
  String get lockDelete => 'Delete';

  @override
  String get lockPatternPad => 'Pattern';

  @override
  String get lockForgot => 'Forgot it?';

  @override
  String get lockForgotTitle => 'Start over?';

  @override
  String get lockForgotHelper => 'You\'ll pair your hubs again.';

  @override
  String get lockForgotHelperPhone => 'This phone\'s cameras are removed.';

  @override
  String get lockForgotConfirm => 'Start over';

  @override
  String get lockBiometricsReason => 'Unlock Camstead';

  @override
  String get lockLocked => 'Camstead is locked';

  @override
  String makerCloudEmail(String maker) {
    return '$maker account';
  }

  @override
  String get makerCloudPassword => 'Account password';

  @override
  String makerCloudSwitch(String maker) {
    return 'Uses $maker\'s servers to connect';
  }

  @override
  String get makerCloudSwitchHelper => 'Video and sound stay at home';

  @override
  String get makerCloudSwitchOff => 'Turn this on to add it';

  @override
  String get makerCloudNoAccount => 'Enter the account\'s email and password';

  @override
  String makerCloudDown(String maker) {
    return '$maker\'s servers didn\'t answer';
  }

  @override
  String makerCloudCaptcha(String maker) {
    return '$maker wants a captcha. Try later';
  }

  @override
  String get makerCloudNotInAccount =>
      'No camera at this address in that account';

  @override
  String makerCloudRefused(String maker) {
    return '$maker refused this login';
  }

  @override
  String get makerCloudCodeTitle => 'Enter the code';

  @override
  String makerCloudCodeSent(String maker, String sentTo) {
    return '$maker sent it to $sentTo';
  }

  @override
  String get makerCloudCode => 'Code';

  @override
  String get makerCloudCodeWrong => 'That code didn\'t work';

  @override
  String get makerCloudCodeEmpty => 'Type the code it sent';

  @override
  String get masksUpdating => 'Updating the picture';

  @override
  String get matterTitle => 'Enter the setup code';

  @override
  String get matterSetup => 'Share it from your other app first';

  @override
  String get matterCode => 'Setup code';

  @override
  String get matterCodeHint => '11 digits';

  @override
  String get matterScan => 'Scan code';

  @override
  String get matterScanned => 'QR code scanned';

  @override
  String get matterScanInstead => 'Type the 11 digits instead';

  @override
  String get matterAddress => 'Address (optional)';

  @override
  String get matterAdd => 'Add';

  @override
  String get matterAdding => 'Joining the camera';

  @override
  String get matterBadCode => 'Check the code\'s digits';

  @override
  String get matterRefused => 'The camera refused this code';

  @override
  String get matterNotFound => 'No camera found. Share it again';

  @override
  String get matterNotCamera => 'This Matter device isn\'t a camera';

  @override
  String get matterAppleTitle => 'Pair with Apple';

  @override
  String get matterAppleSetup => 'Apple\'s setup finds or scans the camera';

  @override
  String get matterApplePair => 'Start pairing';

  @override
  String get matterAppleOld => 'Matter needs iOS 16.1 or later';

  @override
  String get matterAppleNeedsHub => 'Matter needs a hub on iPhone';

  @override
  String get matterAppleUnavailable => 'This device can\'t pair Matter';

  @override
  String get matterAppleStopped => 'Apple\'s setup stopped. Try again';

  @override
  String get matterNoAnswer => 'No answer. Check your cameras';

  @override
  String get mediaSaveDownload => 'Download';

  @override
  String get mediaSaveSavedPhotos => 'Saved to Photos';

  @override
  String get mediaSaveSavedGallery => 'Saved to Gallery';

  @override
  String get mediaSaveSavedFile => 'Saved';

  @override
  String get mediaSaveDenied => 'Allow Camstead to add to Photos';

  @override
  String get mediaSaveSettings => 'Settings';

  @override
  String get mediaSaveNoSpace => 'Not enough space on this device';

  @override
  String get mediaSaveUnsupported => 'This device can\'t keep this file';

  @override
  String get mediaSaveFailed => 'Couldn\'t download it';

  @override
  String get mediaSaveShare => 'Share';

  @override
  String get moreSourcesNoLogin => 'No login needed';

  @override
  String get moreSourcesPattern => 'Camera pattern';

  @override
  String get moreSourcesPatternHelper => 'Its digits, if you drew one';

  @override
  String get networkAwayTitle => 'Away from home?';

  @override
  String get networkAwayHelper => 'Live view away needs a hub';

  @override
  String get networkAwayInfo => 'Watch from anywhere';

  @override
  String get networkOutOfReach => 'Out of reach';

  @override
  String get networkHubOnlyAway =>
      'Without a hub, cameras work only on your Wi-Fi.';

  @override
  String get oauthProject => 'Project ID';

  @override
  String get oauthClientId => 'Client ID';

  @override
  String get oauthClientSecret => 'Client secret';

  @override
  String get oauthSubscription => 'Subscription';

  @override
  String get oauthSubscriptionHint => 'projects/id/subscriptions/name';

  @override
  String get oauthContinue => 'Continue';

  @override
  String get oauthProjectMissing => 'Enter the project ID';

  @override
  String get oauthClientMissing => 'Enter the client ID';

  @override
  String get oauthSecretMissing => 'Enter the client secret';

  @override
  String get oauthSubscriptionInvalid => 'Use the full subscription name';

  @override
  String get oauthClientRefused => 'Client ID or secret is wrong';

  @override
  String get oauthConsentTitle => 'Allow access on Google';

  @override
  String get oauthConsentLine => 'Then copy the page\'s address and paste it';

  @override
  String get oauthOpen => 'Open Google';

  @override
  String get oauthAddress => 'Page address';

  @override
  String get oauthPaste => 'Paste';

  @override
  String get oauthAddressMissing => 'Paste the page\'s address';

  @override
  String get oauthCodeWrong => 'That address didn\'t work';

  @override
  String get onboardingGuideTitle => 'Finish setting up';

  @override
  String get onboardingGuideDone => 'You\'re set up';

  @override
  String onboardingGuideProgress(int done, int total) {
    return '$done of $total done';
  }

  @override
  String get onboardingStepCamera => 'Add a camera';

  @override
  String get onboardingStepAlerts => 'Turn on alerts';

  @override
  String get onboardingStepAway => 'Watch away from home';

  @override
  String get onboardingStepHubOn => 'Keep a hub on';

  @override
  String get onboardingStepHubOnHelper => 'Old phone or computer';

  @override
  String get onboardingStepPhoneAlerts => 'Alerts on your phone';

  @override
  String get onboardingMore => 'More';

  @override
  String get onboardingHideForNow => 'Hide for now';

  @override
  String get onboardingDontShow => 'Don\'t show again';

  @override
  String get onboardingSettingsRow => 'Setup guide';

  @override
  String get onboardingAwayOwnerOnly => 'The owner turns this on';

  @override
  String get onboardingAlertsTitle => 'Know when someone comes';

  @override
  String get onboardingAlertsHelper => 'We\'ll ask your phone first';

  @override
  String get onboardingAlertsAway => 'Away turns alerts on';

  @override
  String get onboardingAlertsTest => 'A test alert follows';

  @override
  String get onboardingAlertsTurnOn => 'Turn on';

  @override
  String get onboardingAlertsNotNow => 'Not now';

  @override
  String get onboardingAlertsBlockedTitle => 'Alerts are off';

  @override
  String get onboardingAlertsBlockedHelper => 'Turn them on in Settings';

  @override
  String get onboardingAlertsOpenSettings => 'Open settings';

  @override
  String get onboardingAlertsOnTitle => 'Alerts are on';

  @override
  String get onboardingAlertsOnHelper => 'Send one to try it';

  @override
  String get onboardingAlertsCloudTitle => 'One more step';

  @override
  String get onboardingAlertsCloudHelper =>
      'Alerts reach phones through the cloud';

  @override
  String get onboardingSendTest => 'Send test';

  @override
  String get onboardingTestSent => 'Test alert sent';

  @override
  String get onboardingTestNotSent => 'Alerts can\'t reach this phone yet';

  @override
  String get onboardingTestTitle => 'Test alert';

  @override
  String get onboardingTestBody => 'Alerts reach this phone';

  @override
  String get onboardingFirewallTitle => 'Let phones reach this hub';

  @override
  String get onboardingFirewallHelper => 'Windows asks to allow Camstead';

  @override
  String get onboardingFirewallReason => 'Phones at home watch through it';

  @override
  String get onboardingFirewallPrivate => 'Only on a Private network';

  @override
  String get onboardingLocalNetworkTitle => 'Find your cameras';

  @override
  String get onboardingLocalNetworkHelper => 'Your Mac will ask next';

  @override
  String get onboardingLocalNetworkReason => 'Cameras and phones on your Wi-Fi';

  @override
  String get onboardingLocalNetworkOffTitle => 'Local network is off';

  @override
  String get onboardingLocalNetworkOffHelper =>
      'Camstead can\'t see your cameras';

  @override
  String get onboardingLocalNetworkStep1 => 'Open System Settings';

  @override
  String get onboardingLocalNetworkStep2 => 'Privacy & Security';

  @override
  String get onboardingLocalNetworkStep3 => 'Local Network: turn on Camstead';

  @override
  String get onboardingLocalNetworkHelp => 'Mac blocking it?';

  @override
  String get onboardingAlertsHere => 'Alerts on this phone';

  @override
  String get onboardingAlertsHereComputer => 'Alerts on this computer';

  @override
  String get onboardingAlertsHelperComputer => 'We\'ll ask your computer first';

  @override
  String get onboardingAlertsOnComputer => 'They show while Camstead runs';

  @override
  String get pairRequestsTitle => 'Requests';

  @override
  String get pairRequestsNone => 'No requests';

  @override
  String get pairRequestsAway => 'From away';

  @override
  String pairRequestsApproveTitle(String name) {
    return 'Let $name in?';
  }

  @override
  String get pairRequestsApprove => 'Approve';

  @override
  String get pairRequestsDeny => 'Deny';

  @override
  String pairRequestsApproved(String name) {
    return '$name approved';
  }

  @override
  String pairRequestsDenied(String name) {
    return '$name denied';
  }

  @override
  String get pairRequestsClosed => 'Already answered';

  @override
  String get pairRequestsFootnote => 'Only approve devices you know';

  @override
  String get pairRequestsNotice => 'Wants to join';

  @override
  String pairRequestsCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count waiting',
      one: '1 waiting',
    );
    return '$_temp0';
  }

  @override
  String get pairRequestsActivityAsked => 'Asked to join';

  @override
  String pairRequestsActivityApproved(String subject) {
    return 'Approved $subject';
  }

  @override
  String pairRequestsActivityDenied(String subject) {
    return 'Denied $subject';
  }

  @override
  String get pairingWelcomeTitle => 'Your cameras, at home';

  @override
  String get pairingWelcomeHelper => 'No subscription needed.';

  @override
  String get pairingFeatureLive => 'Live view in one tap';

  @override
  String get pairingFeatureAlerts => 'Alerts from your cameras';

  @override
  String get pairingFeaturePrivate => 'Private by design';

  @override
  String get pairingPairHub => 'Pair hub';

  @override
  String get pairingTryDemo => 'Try demo';

  @override
  String get pairingSetUpHub => 'Hub setup';

  @override
  String get pairingSetUpHubHelper => 'Starts with a hub at home';

  @override
  String get pairingGetStarted => 'Get started';

  @override
  String get pairingHaveHub => 'I have a hub';

  @override
  String get pairingNoHub => 'No hub yet?';

  @override
  String get pairingPhoneOnly => 'Phone only';

  @override
  String get pairingPhoneOnlyHelper => 'No hub? This phone runs your cameras.';

  @override
  String get pairingPhoneFailed => 'Couldn\'t start on this phone';

  @override
  String get pairingAddHome => 'Add another home';

  @override
  String get pairingAddHomeHubHelper => 'Scan the code it shows';

  @override
  String get pairingAddHomePhoneHelper => 'Watch on their Wi-Fi, no hub needed';

  @override
  String get pairingNameHome => 'Name this home';

  @override
  String get pairingAddHomeAction => 'Add home';

  @override
  String get pairingMoveTitle => 'Move your cameras?';

  @override
  String pairingMoveHelper(int count, String hub) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras from this phone go to $hub.',
      one: '1 camera from this phone goes to $hub.',
    );
    return '$_temp0';
  }

  @override
  String get pairingMove => 'Move';

  @override
  String get pairingMoveLater => 'Not now';

  @override
  String pairingMoved(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras moved',
      one: '1 camera moved',
    );
    return '$_temp0';
  }

  @override
  String pairingMoveStayed(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras stayed',
      one: '1 camera stayed',
    );
    return '$_temp0';
  }

  @override
  String pairingMoveStayedHelper(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'They still work on this phone.',
      one: 'It still works on this phone.',
    );
    return '$_temp0';
  }

  @override
  String get pairingMoveRetry => 'Try again';

  @override
  String get pairingTitle => 'Pair your hub';

  @override
  String get pairingScanHelper => 'Point at the code your hub shows';

  @override
  String get pairingPaste => 'Paste link';

  @override
  String get pairingPasteTitle => 'Paste the link';

  @override
  String get pairingPasteHint => 'camstead://pair?…';

  @override
  String get pairingPair => 'Pair';

  @override
  String pairingConnecting(String hub) {
    return 'Connecting to $hub';
  }

  @override
  String pairingPaired(String hub) {
    return 'Paired with $hub';
  }

  @override
  String get pairingOpenCameras => 'Open cameras';

  @override
  String get pairingTryAgain => 'Try again';

  @override
  String get pairingScanAgain => 'Scan again';

  @override
  String get pairingPinHelper => 'Scan the code on your own hub';

  @override
  String get pairingCameraUnavailable => 'Camera unavailable';

  @override
  String get pairingCameraOff => 'Camera access is off';

  @override
  String get pairingCameraHelper => 'Paste the link instead';

  @override
  String get pairingWaitingTitle => 'Waiting for approval';

  @override
  String pairingWaitingHelper(String hub) {
    return 'Approve it on the hub or an owner\'s phone';
  }

  @override
  String get pairingDenied => 'Request declined';

  @override
  String get pairingExpired => 'Request expired';

  @override
  String get pairingLinkTitle => 'Paste your hub\'s link';

  @override
  String get pairingLinkHelper => 'From an invite or your hub\'s pair command';

  @override
  String get pairingPinHelperLink => 'Use the link from your own hub';

  @override
  String get pairingPasteAgain => 'Paste again';

  @override
  String get pairingApprovalNeeded => 'Ask the owner for an invite';

  @override
  String pairingConfirmTitle(String hub) {
    return 'Pair with $hub?';
  }

  @override
  String get pairingConfirmHelper => 'Only pair a hub you trust';

  @override
  String get pairingPinnedElsewhere => 'Hub already paired';

  @override
  String get pairingPinnedElsewhereHelper =>
      'Forget it in Settings to pair again';

  @override
  String get panesCameraTitle => 'Pick a camera';

  @override
  String get panesCameraHelper => 'Its live view opens here';

  @override
  String get panesClipTitle => 'Pick a clip';

  @override
  String get panesClipHelper => 'It plays here';

  @override
  String get panesSettingsTitle => 'Pick a setting';

  @override
  String get panesSettingsHelper => 'Its page opens here';

  @override
  String get panesBrandTitle => 'Pick a brand';

  @override
  String get panesBrandHelper => 'Its setup opens here';

  @override
  String get perCameraTitle => 'By camera';

  @override
  String get perCameraLive => 'Live';

  @override
  String get perCameraHistory => 'History';

  @override
  String get perCameraNewCameras => 'New cameras follow the switches above';

  @override
  String get perCameraLabel => 'By camera';

  @override
  String get perCameraNoHistoryHere => 'No history from this camera';

  @override
  String perCameraNoHistoryFrom(String camera) {
    return 'No history from $camera';
  }

  @override
  String perCameraNoHistoryCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'No history from $count cameras',
      one: 'No history from 1 camera',
    );
    return '$_temp0';
  }

  @override
  String get plansInfo => 'What\'s this?';

  @override
  String get plansInfoRelayTitle => 'What\'s away viewing?';

  @override
  String get plansInfoRelayDirect => 'Direct when it can';

  @override
  String get plansInfoRelayDirectHelper => 'From most networks. Free.';

  @override
  String get plansInfoRelayVia => 'Through our server';

  @override
  String get plansInfoRelayViaHelper =>
      'Only when a direct line is not possible';

  @override
  String get plansInfoRelayFree => '1 GB free a month';

  @override
  String get plansInfoRelayFreeHelper =>
      'About 2 hours of video. Plus has 20 GB.';

  @override
  String get plansInfoRelayHome => 'Never at home';

  @override
  String get plansInfoRelayHomeHelper => 'On your Wi-Fi, it isn\'t used';

  @override
  String get plansInfoRelayNeedsHub => 'Watching from away runs on a hub';

  @override
  String get plansInfoBackupWhat => 'Your hub\'s setup, encrypted';

  @override
  String get plansInfoBackupWhatHelper =>
      'Cameras, people, settings. Only you have the key';

  @override
  String get plansInfoBackupRestore => 'Restore it any time';

  @override
  String get plansInfoBackupRestoreHelper => 'After a reset, or on a new hub';

  @override
  String get plansInfoBackupKept => 'Kept 90 days after Plus ends';

  @override
  String get plansInfoBackupKeptHelper => 'Then it\'s deleted';

  @override
  String get plansInfoBackupNeedsHub =>
      'It backs up a hub that stays on at home';

  @override
  String get plansInfoRecordingSelfUpload => 'No hub: the camera uploads';

  @override
  String get plansInfoRecordingSelfUploadHelper =>
      'For cameras that can. Not end-to-end encrypted';

  @override
  String get plansInfoSyncWhat => 'Your look on every device';

  @override
  String get plansInfoSyncWhatHelper =>
      'Theme and app settings follow your account';

  @override
  String get plansInfoHistoryTitle => 'Alert history';

  @override
  String get plansInfoHistoryWhat => '30 days of alerts';

  @override
  String get plansInfoHistoryWhatHelper =>
      'Alerts from away stay in your account';

  @override
  String get plansInfoHistoryLimits => 'Higher alert limits';

  @override
  String get plansInfoHistoryLimitsHelper =>
      'More alerts an hour from busy cameras';

  @override
  String get plansInfoRecordingTitle => 'Cloud recording';

  @override
  String get plansInfoRecordingWhat => 'Per camera, a month';

  @override
  String get plansInfoRecordingWhatHelper =>
      'Priced by what you choose to record';

  @override
  String get plansInfoRecordingChoose => 'Events or 24/7';

  @override
  String get plansInfoRecordingChooseHelper =>
      'Standard or HD, kept 1 to 90 days';

  @override
  String get plansInfoRecordingSealed => 'Encrypted on your hub';

  @override
  String get plansInfoRecordingSealedHelper =>
      'Only your hub can open the clips';

  @override
  String get plansInfoRecordingSeparate => 'Separate from Plus';

  @override
  String get plansInfoRecordingSeparateHelper => 'Change or stop it any time';

  @override
  String get plansRecordingHelper => 'Per camera, priced by what you record';

  @override
  String get plansRecordingEvents7 => 'Events, kept 7 days';

  @override
  String get plansRecordingContinuous7 => '24/7, kept 7 days';

  @override
  String get plansRecordingHd30 => '24/7 in HD, kept 30 days';

  @override
  String get plansRecordingTypical =>
      'Typical prices. Yours depends on your setup';

  @override
  String get plansRecordingSetUp => 'Set up';

  @override
  String get plansTitle => 'Camstead Plus';

  @override
  String get plansRowTitle => 'Plan';

  @override
  String get plansFree => 'Free';

  @override
  String get plansPlus => 'Plus';

  @override
  String get plansLifetime => 'Lifetime Plus';

  @override
  String get plansFreePlan => 'Free plan';

  @override
  String get plansStateFree => 'Remote view and alerts, free';

  @override
  String plansStateTrial(String date) {
    return 'Free month until $date';
  }

  @override
  String plansStateRenews(String date) {
    return 'Renews $date';
  }

  @override
  String plansStateEnds(String date) {
    return 'Ends $date, won\'t renew';
  }

  @override
  String plansStateGrace(String date) {
    return 'Payment failed. Fix by $date';
  }

  @override
  String get plansStateGraceNoDate => 'Payment failed. Update it in your store';

  @override
  String get plansStateHold => 'On hold until payment goes through';

  @override
  String plansStateExpired(String date) {
    return 'Ended $date';
  }

  @override
  String get plansStateEndedNoDate => 'Ended';

  @override
  String get plansStateRefunded => 'Refunded, back to free';

  @override
  String get plansStateLifetime => 'Lifetime';

  @override
  String plansRelayMonthly(String amount) {
    return '$amount of away viewing a month';
  }

  @override
  String plansRelayExtra(String amount) {
    return '+ $amount more away viewing';
  }

  @override
  String plansRelayTopups(String amount) {
    return '$amount of top-ups left';
  }

  @override
  String get plansLoadFailed => 'Couldn\'t load your plan.';

  @override
  String get plansSignInTitle => 'Sign in to buy';

  @override
  String get plansSignInHelper => 'Plans belong to your account.';

  @override
  String get plansSignIn => 'Sign in';

  @override
  String get plansSectionPlus => 'Plus';

  @override
  String get plansMonthly => 'Monthly';

  @override
  String get plansYearly => 'Yearly';

  @override
  String plansPerMonth(String price) {
    return '$price a month';
  }

  @override
  String plansPerYear(String price) {
    return '$price a year';
  }

  @override
  String plansOnce(String price) {
    return '$price once';
  }

  @override
  String get plansFreeMonth => '1 month free';

  @override
  String get plansFounder => 'Founder price';

  @override
  String plansFounderLeft(int left, String date) {
    return '$left left, until $date';
  }

  @override
  String get plansFounderFirst => 'For the first 1,000 buyers';

  @override
  String get plansLifetimeHelper => 'Pay once, 5 GB of away viewing a month';

  @override
  String get plansLifetimeTerms => 'Lasts as long as our cloud runs';

  @override
  String get plansCurrent => 'Current';

  @override
  String get plansTryFree => 'Try free';

  @override
  String get plansSubscribe => 'Subscribe';

  @override
  String get plansBuy => 'Buy';

  @override
  String get plansSwitch => 'Switch';

  @override
  String get plansFeatureRelay => '20 GB of away viewing a month';

  @override
  String get plansFeatureBackup => 'Encrypted hub backup';

  @override
  String get plansFeatureSync => 'Settings sync';

  @override
  String get plansFeatureHistory => '30 days of alert history';

  @override
  String get plansSectionRelay => 'More away viewing';

  @override
  String plansExtra(String amount) {
    return 'Extra $amount';
  }

  @override
  String get plansExtraHelper => 'Added every month';

  @override
  String plansTopup(String amount) {
    return 'Top-up $amount';
  }

  @override
  String get plansTopupHelper => 'Never expires';

  @override
  String plansTopupLeft(String amount) {
    return 'Never expires, $amount left';
  }

  @override
  String get plansUnavailable => 'Not sold here';

  @override
  String get plansRestore => 'Restore purchases';

  @override
  String get plansManage => 'Change or cancel in your store\'s settings.';

  @override
  String get plansEndsTitle => 'When a plan ends';

  @override
  String get plansEndsRelay => 'Back to 1 GB a month';

  @override
  String get plansEndsBackups => 'Hub backups stay for 90 days';

  @override
  String get plansEndsLocal => 'Your cameras and clips stay';

  @override
  String get plansPurchased => 'Thanks, you\'re all set';

  @override
  String plansRestored(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count purchases restored',
      one: '1 purchase restored',
    );
    return '$_temp0';
  }

  @override
  String get plansNothingToRestore => 'Nothing to restore';

  @override
  String get plansPending => 'Waiting for the payment';

  @override
  String get plansMoved => 'Moved to this account';

  @override
  String get plansFailed => 'Couldn\'t finish. Try again.';

  @override
  String get plansStoreFailed => 'The store didn\'t answer. Try again.';

  @override
  String get plansRefused => 'The store didn\'t confirm this purchase.';

  @override
  String get plansOtherAccountTitle => 'Bought on another account';

  @override
  String get plansOtherAccountHelper =>
      'Move it here? The other account loses it.';

  @override
  String get plansMoveHere => 'Move here';

  @override
  String get plansNotNow => 'Not now';

  @override
  String get plansGetMore => 'Get more';

  @override
  String get plansGetMoreTitle => 'Get more away viewing';

  @override
  String plansGetMoreUsed(String used, String limit) {
    return '$used of $limit used';
  }

  @override
  String plansGetMoreResets(String date) {
    return 'Resets $date';
  }

  @override
  String get plansGetMorePlus => '20 GB a month, backups and more';

  @override
  String get plansSeeAll => 'All plans';

  @override
  String get plansGetMoreOwner => 'Covers hubs linked to your account.';

  @override
  String get plansRefresh => 'Refresh';

  @override
  String get plansStripeManage => 'Manage';

  @override
  String get plansStripeWaitTitle => 'Finish in your browser';

  @override
  String get plansStripeWaitHelper => 'This updates when you\'re done';

  @override
  String get plansStripeNotYet => 'Not finished yet';

  @override
  String get plansStripeRefreshed => 'Up to date';

  @override
  String get plansStripeNothingToManage => 'Nothing to manage yet';

  @override
  String get plansStripeAlreadyYours => 'You have this already';

  @override
  String get plansElsewhereApple => 'Renews in the App Store';

  @override
  String get plansElsewhereGoogle => 'Renews in Google Play';

  @override
  String get plansElsewhereOther => 'Renews in another store';

  @override
  String get plansElsewhereHelper => 'Change or cancel it there';

  @override
  String get plansManageAppStore => 'Change or cancel in the App Store.';

  @override
  String get plansManageGooglePlay => 'Change or cancel in Google Play.';

  @override
  String get plansManageComputer => 'Change or cancel on your computer.';

  @override
  String get plansStripeFootnote => 'Paid through Stripe, in US dollars.';

  @override
  String get plansBrowserFailed => 'Couldn\'t open your browser.';

  @override
  String get plansChoose => 'Choose a plan';

  @override
  String get plansTabFree => 'Free';

  @override
  String get plansTabUnlimited30 => 'Unlimited 30';

  @override
  String get plansTabUnlimited180 => 'Unlimited 180';

  @override
  String get plansTabAi => 'Cloud AI';

  @override
  String get plansBundleUnlimited30 => 'Cloud Unlimited 30';

  @override
  String get plansBundleUnlimited180 => 'Cloud Unlimited 180';

  @override
  String get plansBundleAi => 'Cloud AI';

  @override
  String get plansFreeTitle => 'Free, always';

  @override
  String get plansFreeHelper => 'No account or card needed';

  @override
  String get plansRecommended => 'Recommended';

  @override
  String plansSave(int percent) {
    return 'Save $percent%';
  }

  @override
  String get plansCheckLive => 'Live view, home and away';

  @override
  String get plansCheckAlerts => 'Alerts with pictures';

  @override
  String get plansCheckHub => '24/7 recording on your hub';

  @override
  String get plansCheckCameras => 'Unlimited cameras';

  @override
  String get plansCheckLocalAi => 'Local AI: detection, search';

  @override
  String get plansCheckFree => 'Everything in Free';

  @override
  String get plansCheckPlus => 'Everything in Plus';

  @override
  String get plansCheckCloud => 'Every camera in the cloud';

  @override
  String get plansCheck30 => 'Clips kept 30 days';

  @override
  String get plansCheck180 => 'Clips kept up to 180 days';

  @override
  String get plansCheckCloudAi => 'Cloud AI on your events';

  @override
  String plansCheckAiEvents(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return '$countString descriptions a day';
  }

  @override
  String plansCheckAiQuestions(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return '$countString questions a day';
  }

  @override
  String plansFairUse(String size) {
    return 'Fair use: $size of cloud storage';
  }

  @override
  String plansBundleTermsMonthly(String price) {
    return '$price/month. Cancel anytime.';
  }

  @override
  String plansBundleTermsYearly(String price) {
    return '$price/year. Cancel anytime.';
  }

  @override
  String get plansMorePlans => 'More plans';

  @override
  String get plansNowTitle => 'What your plan does';

  @override
  String get plansNowRecording30 => 'Every camera, event clips for 30 days';

  @override
  String get plansNowRecording180 => 'Every camera, event clips up to 180 days';

  @override
  String get plansNowAi => 'Turn on descriptions and Ask';

  @override
  String get plansStorageTitle => 'Cloud storage';

  @override
  String plansStorageUsed(String used, String cap) {
    return '$used of $cap';
  }

  @override
  String get plansStorageOk => 'Every camera recording';

  @override
  String get plansStorageWarn => 'Almost full';

  @override
  String get plansStorageFull => 'Full: main stream paused';

  @override
  String get plansStorageThinned => 'Oldest days removed to fit';

  @override
  String get ptzTitle => 'Pan and tilt';

  @override
  String get ptzHint => 'Presets, guard and tracking';

  @override
  String get ptzUnsupported => 'This camera can\'t turn';

  @override
  String get ptzNothing => 'Nothing to set here';

  @override
  String get ptzNothingHint => 'Turn it from live view';

  @override
  String get ptzPresets => 'Presets';

  @override
  String get ptzPresetsNone => 'No presets yet';

  @override
  String get ptzPresetsFromLive => 'Save new ones from live view';

  @override
  String get ptzPresetsListOnly => 'This camera can\'t list its presets';

  @override
  String get ptzPresetName => 'Preset name';

  @override
  String get ptzPresetSave => 'Save here';

  @override
  String get ptzPresetSaveTitle => 'Save this view';

  @override
  String get ptzPresetSaved => 'Preset saved';

  @override
  String get ptzPresetRenameTitle => 'Rename preset';

  @override
  String get ptzPresetRenameHint => 'The camera turns to it first';

  @override
  String get ptzPresetRenamed => 'Preset renamed';

  @override
  String get ptzPresetGo => 'Go there';

  @override
  String get ptzPresetDelete => 'Delete';

  @override
  String ptzPresetDeleteTitle(String name) {
    return 'Delete $name?';
  }

  @override
  String get ptzPresetDeleted => 'Preset deleted';

  @override
  String get ptzPresetsFull => 'No room for more presets';

  @override
  String get ptzGuard => 'Guard position';

  @override
  String get ptzGuardReturn => 'Return to guard';

  @override
  String get ptzGuardAfter => 'After';

  @override
  String get ptzGuardNotSet => 'Set a guard position first';

  @override
  String get ptzGuardSetHere => 'Set guard here';

  @override
  String get ptzGuardSetHereHint => 'Where the camera points now';

  @override
  String get ptzGuardSetTitle => 'Set guard here?';

  @override
  String get ptzGuardSet => 'Set';

  @override
  String get ptzGuardGo => 'Go to guard';

  @override
  String get ptzGuardChip => 'Guard';

  @override
  String get ptzPatrol => 'Patrol';

  @override
  String get ptzPatrolRunning => 'Patrol now';

  @override
  String get ptzPatrolStops => 'Stops';

  @override
  String ptzPatrolStopCount(int n) {
    String _temp0 = intl.Intl.pluralLogic(
      n,
      locale: localeName,
      other: '$n presets',
      one: '1 preset',
      zero: 'None',
    );
    return '$_temp0';
  }

  @override
  String get ptzPatrolNeedsTwo => 'Pick two presets or more';

  @override
  String get ptzPatrolDwell => 'Wait at each';

  @override
  String get ptzPatrolSpeed => 'Speed';

  @override
  String get ptzTracking => 'Auto tracking';

  @override
  String get ptzTrackingHint => 'Follows people and pets';

  @override
  String get ptzCalibrate => 'Calibrate';

  @override
  String get ptzCalibrateHint => 'Turns to its limits and back';

  @override
  String get ptzCalibrateTitle => 'Calibrate the motors?';

  @override
  String get ptzCalibrating => 'Calibrating';

  @override
  String get ptzSaved => 'Saved';

  @override
  String get ptzChanged => 'Changed elsewhere. Showing the latest';

  @override
  String ptzSeconds(int n) {
    return '$n s';
  }

  @override
  String get ptzAdd => 'Add';

  @override
  String get ptzAddPreset => 'Save a preset';

  @override
  String get ptzPresetsEdit => 'Edit';

  @override
  String get recordingsTitle => 'Recordings';

  @override
  String get recordingsSdCard => 'SD card recordings';

  @override
  String get recordingsSdCardHint => 'What the camera saved itself';

  @override
  String get recordingsNone => 'No recordings on the card';

  @override
  String get recordingsEmptyDay => 'Nothing recorded this day';

  @override
  String recordingsCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count recordings',
      one: '1 recording',
    );
    return '$_temp0';
  }

  @override
  String get sdCardSchedule => 'Card schedule';

  @override
  String get sdCardScheduleHint => 'When the card records, hour by hour';

  @override
  String get sdCardRecordsWhen => 'Records on the card';

  @override
  String get sdCardScheduleNote =>
      'Events include the seconds before and after';

  @override
  String get sdCardBothStreams => 'Each recording is kept in Standard and HD';

  @override
  String get sdCardUnsupported => 'This card has no schedule';

  @override
  String get sdCardSaved => 'Card schedule saved';

  @override
  String get sdCardHdSlower => 'HD files are larger and open slower';

  @override
  String get settingsHubSectionPhone => 'Phone only';

  @override
  String get settingsPhoneOnlyHint =>
      'Runs your cameras while Camstead is open';

  @override
  String get settingsHubOnlyTitle => 'Needs a hub';

  @override
  String get settingsHubOnlyBadge => 'Needs a hub at home';

  @override
  String get settingsHubOnlyCloudRecording =>
      'Cloud recording needs a hub that stays on.';

  @override
  String get settingsHubOnlyHomeAway =>
      'A hub switches it with the app closed.';

  @override
  String get settingsHubOnlyClipStorage =>
      'A hub copies clips to your storage.';

  @override
  String get settingsHubOnlyAutomations =>
      'A hub runs your rules with the app closed.';

  @override
  String get settingsHubOnlyRecordToPhone =>
      'A hub records 24/7 with the app closed.';

  @override
  String get settingsHubOnlyTimelapse =>
      'A hub keeps it going with the app closed.';

  @override
  String get settingsHubOnlyInfo => 'Run it with the app closed';

  @override
  String get settingsHubOnlyCard => 'The camera\'s SD card';

  @override
  String get settingsHubOnlyCardHelper => '24/7 or on events, no hub needed';

  @override
  String get settingsHubOnlyOrHub => 'Or keep a hub at home:';

  @override
  String get settingsHubOnlyComputer => 'A computer at home';

  @override
  String get settingsHubOnlyComputerHelper =>
      'Mac, Windows or Linux, always on';

  @override
  String get settingsHubOnlyThisPhoneHelper =>
      'Kept plugged in at home, as the hub';

  @override
  String get settingsHubOnlyOldPhone => 'An old Android phone';

  @override
  String get settingsHubOnlyOldPhoneHelper => 'Plugged in, set as hub';

  @override
  String get settingsHubOnlyCamerasStay =>
      'Your cameras stay on your Wi-Fi either way.';

  @override
  String get settingsHubOnlyPair => 'Pair hub';

  @override
  String get settingsHubOnlySeeHow => 'See how';

  @override
  String get settingsTitle => 'Settings';

  @override
  String get settingsAppearance => 'Appearance';

  @override
  String get settingsHubSection => 'Your hub';

  @override
  String get settingsHub => 'Hub';

  @override
  String get settingsCameras => 'Cameras';

  @override
  String get settingsPairHub => 'Pair a hub';

  @override
  String get settingsLeaveDemo => 'Leave demo';

  @override
  String get settingsAboutSection => 'Camstead';

  @override
  String get settingsAbout => 'About';

  @override
  String get settingsPreview => 'Preview';

  @override
  String get settingsSampleCamera => 'Living Room';

  @override
  String get settingsTheme => 'Theme';

  @override
  String get settingsThemes => 'Themes';

  @override
  String get settingsThemeAuto => 'Auto';

  @override
  String get settingsSeeAll => 'See all';

  @override
  String get settingsAccent => 'Accent';

  @override
  String get settingsAccentTheme => 'Theme color';

  @override
  String get settingsAccentCustom => 'Custom color';

  @override
  String settingsAccentHue(int deg) {
    return 'Hue $deg°';
  }

  @override
  String get settingsFont => 'Font';

  @override
  String get settingsFontSample => 'Aa';

  @override
  String get settingsFontTheme => 'Theme';

  @override
  String get settingsFontJakarta => 'Jakarta';

  @override
  String get settingsFontInter => 'Inter';

  @override
  String get settingsFontManrope => 'Manrope';

  @override
  String get settingsFontGrotesk => 'Grotesk';

  @override
  String get settingsTextSize => 'Text size';

  @override
  String settingsPercent(int n) {
    return '$n%';
  }

  @override
  String get settingsCorners => 'Corners';

  @override
  String get settingsCornersTheme => 'Theme';

  @override
  String get settingsCornersSharp => 'Sharp';

  @override
  String get settingsCornersStandard => 'Standard';

  @override
  String get settingsCornersRound => 'Round';

  @override
  String get settingsMotion => 'Motion';

  @override
  String get settingsMotionFull => 'Full';

  @override
  String get settingsMotionReduced => 'Reduced';

  @override
  String get settingsHaptics => 'Haptics';

  @override
  String get settingsGrid => 'Camera grid';

  @override
  String get settingsGridLarge => 'Large';

  @override
  String get settingsGridGrid => 'Grid';

  @override
  String get settingsGridList => 'List';

  @override
  String get settingsOverlayName => 'Camera name';

  @override
  String get settingsOverlayBadges => 'Activity badges';

  @override
  String get settingsOverlayTime => 'Timestamp';

  @override
  String get settingsReset => 'Reset all';

  @override
  String get settingsRenameHub => 'Rename hub';

  @override
  String get settingsRenamed => 'Renamed';

  @override
  String get settingsRole => 'You are';

  @override
  String get settingsVersion => 'Version';

  @override
  String get settingsAddress => 'Address';

  @override
  String get settingsConnection => 'Connected via';

  @override
  String get settingsRouteLan => 'Home network';

  @override
  String get settingsRouteVpn => 'Private network';

  @override
  String get settingsRouteRelay => 'Away link';

  @override
  String get settingsAway => 'Away from home';

  @override
  String get settingsAwayVpn => 'Your VPN';

  @override
  String get settingsAwayHelper => 'Helper';

  @override
  String get settingsAwayBoth => 'VPN + helper';

  @override
  String get settingsAwayWorks => 'Works';

  @override
  String get settingsAwayOff => 'Home only';

  @override
  String get settingsAwayCamstead => 'Camstead cloud';

  @override
  String get settingsAwayCustom => 'Your own helper';

  @override
  String get settingsAwayIntro => 'How you reach cameras when out.';

  @override
  String get settingsAwayCamsteadHelper => 'Watch and get alerts anywhere';

  @override
  String get settingsAwayOffHelper => 'No watching or alerts when out';

  @override
  String get settingsAwayOffConfirm => 'Turn off away access?';

  @override
  String get settingsAwayOffConfirmHelper =>
      'Watching and alerts stop when you\'re out';

  @override
  String get settingsAwayCustomHelper => 'For self-hosters.';

  @override
  String get settingsAwayCustomField => 'Helper address';

  @override
  String get settingsAwayLocked => 'Set on the hub.';

  @override
  String get settingsAwayOnline => 'Connected';

  @override
  String get settingsAwayConnecting => 'Connecting…';

  @override
  String get settingsAwaySaved => 'Saved';

  @override
  String get settingsDevices => 'Paired devices';

  @override
  String get settingsActivity => 'Activity';

  @override
  String get settingsActivityEmpty => 'Nothing yet';

  @override
  String get settingsActivityMore => 'Show more';

  @override
  String get settingsActivityPaired => 'Joined';

  @override
  String settingsActivityDeviceRemoved(String subject) {
    return 'Removed $subject';
  }

  @override
  String get settingsActivityInvite => 'Made an invite';

  @override
  String get settingsActivityHubRenamed => 'Renamed the hub';

  @override
  String get settingsActivityHubRenamedPhone => 'Changed the name';

  @override
  String get settingsActivityHome => 'Set to Home';

  @override
  String get settingsActivityAway => 'Set to Away';

  @override
  String get settingsActivityAutomation => 'Changed Home & Away';

  @override
  String settingsActivityCameraAdded(String subject) {
    return 'Added $subject';
  }

  @override
  String settingsActivityCameraRenamed(String subject) {
    return 'Renamed $subject';
  }

  @override
  String settingsActivityCameraRemoved(String subject) {
    return 'Removed $subject';
  }

  @override
  String settingsActivityCameraSettings(String subject) {
    return 'Changed $subject settings';
  }

  @override
  String settingsActivityPrivacyOn(String subject) {
    return 'Privacy on: $subject';
  }

  @override
  String settingsActivityPrivacyOff(String subject) {
    return 'Privacy off: $subject';
  }

  @override
  String settingsActivityLightOn(String subject) {
    return 'Light on: $subject';
  }

  @override
  String settingsActivityLightOff(String subject) {
    return 'Light off: $subject';
  }

  @override
  String settingsActivitySirenOn(String subject) {
    return 'Siren on: $subject';
  }

  @override
  String settingsActivitySirenOff(String subject) {
    return 'Siren off: $subject';
  }

  @override
  String settingsActivityWatched(String subject) {
    return 'Watched $subject';
  }

  @override
  String settingsActivityTalked(String subject) {
    return 'Talked through $subject';
  }

  @override
  String settingsActivityRecorded(String subject) {
    return 'Recorded $subject';
  }

  @override
  String settingsActivityStoppedRecording(String subject) {
    return 'Stopped recording $subject';
  }

  @override
  String get settingsActivityEventDeleted => 'Deleted an event';

  @override
  String get settingsActivityClipDeleted => 'Deleted a clip';

  @override
  String get settingsActivityStorage => 'Changed clip storage';

  @override
  String get settingsActivityCloud => 'Changed away access';

  @override
  String get settingsActivityAccountLinked => 'Linked the hub to an account';

  @override
  String get settingsActivityAccountUnlinked => 'Unlinked the hub';

  @override
  String get settingsActivityRejoined => 'Rejoined as owner';

  @override
  String get settingsActivityRejoinedMember => 'Rejoined by signing in';

  @override
  String get settingsActivityRestored => 'Restored from a backup';

  @override
  String settingsActivityJoinApproved(String subject) {
    return 'Let someone see $subject';
  }

  @override
  String get settingsRelay => 'Away viewing this month';

  @override
  String settingsRelayUsage(String used, String limit) {
    return '$used of $limit';
  }

  @override
  String settingsRelayResets(String date) {
    return 'Resets $date';
  }

  @override
  String get settingsRelayLimited => 'Limit reached';

  @override
  String get settingsRelayPaused => 'Paused';

  @override
  String settingsActivityRoleChanged(String subject) {
    return 'Changed $subject\'s role';
  }

  @override
  String settingsActivityAccessChanged(String subject) {
    return 'Changed $subject\'s cameras';
  }

  @override
  String settingsActivityGroupCreated(String subject) {
    return 'Created $subject';
  }

  @override
  String settingsActivityGroupChanged(String subject) {
    return 'Changed $subject';
  }

  @override
  String settingsActivityGroupDeleted(String subject) {
    return 'Deleted $subject';
  }

  @override
  String get settingsActivityOther => 'Changed something';

  @override
  String settingsDeviceCurrent(String name) {
    return '$name · This device';
  }

  @override
  String get settingsDeviceRemoved => 'Device removed';

  @override
  String get settingsInvite => 'Invite family';

  @override
  String get settingsInviteTitle => 'Invite family';

  @override
  String get settingsInviteHelper => 'Scan it, or send the link';

  @override
  String settingsInviteExpires(String time) {
    return 'Works until $time';
  }

  @override
  String get settingsForget => 'Forget hub';

  @override
  String get settingsForgetTitle => 'Forget this hub?';

  @override
  String get settingsForgetHelper => 'You can pair again any time';

  @override
  String settingsRemoveCamera(String name) {
    return 'Remove $name?';
  }

  @override
  String get settingsCameraRemoved => 'Camera removed';

  @override
  String settingsVersionValue(String version, String build) {
    return 'Version $version ($build)';
  }

  @override
  String get settingsOpenSource => 'Open source · MPL-2.0';

  @override
  String get settingsLicenses => 'Licenses';

  @override
  String get settingsSourceCode => 'Source code';

  @override
  String get settingsControlSounds => 'Sounds';

  @override
  String get settingsControlDisplay => 'Display';

  @override
  String get settingsControlLights => 'Lights';

  @override
  String get settingsControlRecording => 'Camera recording';

  @override
  String get settingsControlTracking => 'Auto tracking';

  @override
  String get settingsControlMaintenance => 'Maintenance';

  @override
  String get settingsControlTime => 'Time sync';

  @override
  String get settingsControlDevice => 'Device info';

  @override
  String get settingsControlNetwork => 'Network information';

  @override
  String get settingsControlStorage => 'Camera storage';

  @override
  String get settingsControlSpeakerVolume => 'Speaker volume';

  @override
  String get settingsControlRecordAudio => 'Record audio';

  @override
  String get settingsControlDayNight => 'Day and night';

  @override
  String get settingsControlDayNightThreshold => 'Night threshold';

  @override
  String get settingsControlMirror => 'Mirror image';

  @override
  String get settingsControlFlip => 'Flip image';

  @override
  String get settingsControlAntiFlicker => 'Flicker control';

  @override
  String get settingsControlBacklight => 'Backlight';

  @override
  String get settingsControlExposure => 'Exposure';

  @override
  String get settingsControlWhiteBalance => 'White balance';

  @override
  String get settingsControlRedGain => 'Red level';

  @override
  String get settingsControlBlueGain => 'Blue level';

  @override
  String get settingsControlNoiseReduction => 'Noise reduction';

  @override
  String get settingsControlHdr => 'HDR';

  @override
  String get settingsControlShowName => 'Show camera name';

  @override
  String get settingsControlOverlayName => 'Camera name';

  @override
  String get settingsControlNamePosition => 'Name position';

  @override
  String get settingsControlShowTime => 'Show time';

  @override
  String get settingsControlTimePosition => 'Time position';

  @override
  String get settingsControlWatermark => 'Watermark';

  @override
  String get settingsControlHdBitrate => 'HD bitrate';

  @override
  String get settingsControlHdFps => 'HD frame rate';

  @override
  String get settingsControlSdBitrate => 'Standard bitrate';

  @override
  String get settingsControlSdFps => 'Standard frame rate';

  @override
  String get settingsControlInfrared => 'Infrared lights';

  @override
  String get settingsControlStatusLight => 'Status light';

  @override
  String get settingsControlRecordingEnabled => 'Record to card';

  @override
  String get settingsControlOverwrite => 'Overwrite old recordings';

  @override
  String get settingsControlPreRecording => 'Record before events';

  @override
  String get settingsControlPostRecording => 'Record after events';

  @override
  String get settingsControlRecordAlways => 'Record around the clock';

  @override
  String get settingsControlAutoTracking => 'Follow movement';

  @override
  String get settingsControlTrackingStop => 'Return after stopping';

  @override
  String get settingsControlTrackingLost => 'Return after losing subject';

  @override
  String get settingsControlAutoReboot => 'Scheduled restart';

  @override
  String get settingsControlRebootDay => 'Restart day';

  @override
  String get settingsControlRebootHour => 'Restart hour';

  @override
  String get settingsControlRebootMinute => 'Restart minute';

  @override
  String get settingsControlNtpEnabled => 'Automatic time';

  @override
  String get settingsControlNtpServer => 'Time server';

  @override
  String get settingsControlNtpPort => 'Time server port';

  @override
  String get settingsControlNtpInterval => 'Sync interval';

  @override
  String get settingsControlDeviceName => 'Device name';

  @override
  String get settingsControlModel => 'Model';

  @override
  String get settingsControlHardware => 'Hardware';

  @override
  String get settingsControlFirmware => 'Firmware';

  @override
  String get settingsControlBuildDate => 'Build date';

  @override
  String get settingsControlSerial => 'Serial number';

  @override
  String get settingsControlActiveLink => 'Connection';

  @override
  String get settingsControlAddressMode => 'Address mode';

  @override
  String get settingsControlIpAddress => 'IP address';

  @override
  String get settingsControlSubnetMask => 'Subnet mask';

  @override
  String get settingsControlGateway => 'Gateway';

  @override
  String get settingsControlDnsPrimary => 'Primary DNS';

  @override
  String get settingsControlDnsSecondary => 'Secondary DNS';

  @override
  String get settingsControlMacAddress => 'MAC address';

  @override
  String get settingsControlWifiSignal => 'Wi-Fi signal';

  @override
  String get settingsControlCardCapacity => 'Card capacity';

  @override
  String get settingsControlCardFree => 'Free space';

  @override
  String get settingsControlCardMounted => 'Card connected';

  @override
  String get settingsControlCardFormatted => 'Card formatted';

  @override
  String get settingsChoice0 => 'Auto';

  @override
  String get settingsChoice1 => 'Color';

  @override
  String get settingsChoice2 => 'Black and white';

  @override
  String get settingsChoice3 => 'On';

  @override
  String get settingsChoice4 => 'Off';

  @override
  String get settingsChoice5 => 'Other';

  @override
  String get settingsChoice6 => '50 Hz';

  @override
  String get settingsChoice7 => '60 Hz';

  @override
  String get settingsChoice8 => 'Backlight correction';

  @override
  String get settingsChoice9 => 'Dynamic range';

  @override
  String get settingsChoice10 => 'Low noise';

  @override
  String get settingsChoice11 => 'Less motion blur';

  @override
  String get settingsChoice12 => 'Manual';

  @override
  String get settingsChoice13 => 'Upper left';

  @override
  String get settingsChoice14 => 'Top center';

  @override
  String get settingsChoice15 => 'Upper right';

  @override
  String get settingsChoice16 => 'Lower left';

  @override
  String get settingsChoice17 => 'Bottom center';

  @override
  String get settingsChoice18 => 'Lower right';

  @override
  String get settingsChoice19 => '15 seconds';

  @override
  String get settingsChoice20 => '30 seconds';

  @override
  String get settingsChoice21 => '1 minute';

  @override
  String get settingsChoice22 => 'Every day';

  @override
  String get settingsChoice23 => 'Sunday';

  @override
  String get settingsChoice24 => 'Monday';

  @override
  String get settingsChoice25 => 'Tuesday';

  @override
  String get settingsChoice26 => 'Wednesday';

  @override
  String get settingsChoice27 => 'Thursday';

  @override
  String get settingsChoice28 => 'Friday';

  @override
  String get settingsChoice29 => 'Saturday';

  @override
  String get settingsChoiceCustom => 'Custom schedule';

  @override
  String get settingsCameraControls => 'On the camera';

  @override
  String settingsCameraAdvancedTitle(String name) {
    return '$name: advanced';
  }

  @override
  String get settingsControlUnknown => 'Setting';

  @override
  String get settingsControlsUnsupported => 'No supported controls';

  @override
  String get settingsControlsOwner => 'Owner or admin access needed';

  @override
  String get settingsControlsSaved => 'Camera updated';

  @override
  String get settingsControlsChanged => 'Setting changed. Reload and retry.';

  @override
  String settingsControlsRange(int min, int max) {
    return '$min to $max';
  }

  @override
  String settingsControlsGiB(String value) {
    return '$value GiB';
  }

  @override
  String get settingsControlsYes => 'Yes';

  @override
  String get settingsControlsNo => 'No';

  @override
  String settingsValueSeconds(String value) {
    return '$value seconds';
  }

  @override
  String settingsValueMinutes(String value) {
    return '$value minutes';
  }

  @override
  String settingsValueFps(String value) {
    return '$value fps';
  }

  @override
  String settingsValueKbps(String value) {
    return '$value kbps';
  }

  @override
  String settingsValuePercent(String value) {
    return '$value%';
  }

  @override
  String get settingsHomeAway => 'Home & Away';

  @override
  String get settingsClipStorage => 'Clip storage';

  @override
  String get settingsClipStorageHint => 'Where clips go and how long they stay';

  @override
  String get settingsStorageSaveTo => 'Save clips to';

  @override
  String get settingsStorageHub => 'Hub';

  @override
  String get settingsStorageFolder => 'Folder';

  @override
  String get settingsStorageBucket => 'Bucket';

  @override
  String get settingsStorageHubHelper => 'Clips stay on the hub\'s disk';

  @override
  String get settingsStorageFolderHelper => 'A NAS folder mounted on the hub';

  @override
  String get settingsStorageBucketHelper => 'Any S3-compatible bucket';

  @override
  String get settingsStoragePath => 'Folder path';

  @override
  String get settingsStorageChoose => 'Choose';

  @override
  String get settingsStorageNone => 'None';

  @override
  String get settingsStorageService => 'Service';

  @override
  String get settingsStorageServiceAws => 'Amazon S3';

  @override
  String get settingsStorageServiceR2 => 'Cloudflare R2';

  @override
  String get settingsStorageServiceB2 => 'Backblaze B2';

  @override
  String get settingsStorageServiceWasabi => 'Wasabi';

  @override
  String get settingsStorageServiceOther => 'Other';

  @override
  String get settingsStorageOtherHelper =>
      'MinIO, a NAS\'s S3 app or another S3 service';

  @override
  String get settingsStorageAccount => 'Account ID';

  @override
  String get settingsStorageEndpoint => 'Endpoint';

  @override
  String get settingsStorageRegion => 'Region';

  @override
  String get settingsStorageBucketName => 'Bucket name';

  @override
  String get settingsStoragePrefix => 'Folder in bucket';

  @override
  String get settingsStorageAccessKey => 'Access key';

  @override
  String get settingsStorageSecretKey => 'Secret key';

  @override
  String get settingsStorageSecretSaved => 'Saved';

  @override
  String get settingsStorageSecretMissing => 'Not set';

  @override
  String get settingsStorageKeep => 'Keeping clips';

  @override
  String get settingsStorageDeleteAfter => 'Delete after';

  @override
  String get settingsStorageHubCopy => 'Keep a copy on the hub';

  @override
  String get settingsStorageHubCopyHelper =>
      'Older clips play from your folder or bucket';

  @override
  String get settingsStorageUntilCopied => 'Until copied';

  @override
  String settingsStorageDays(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count days',
      one: '1 day',
    );
    return '$_temp0';
  }

  @override
  String get settingsStorageSaved => 'Saved';

  @override
  String get settingsStorageUnreachable => 'Can\'t use that place';

  @override
  String get settingsStorageCheck => 'Check the path, bucket and keys';

  @override
  String get settingsStorageCopying => 'Copying';

  @override
  String get settingsStorageCopied => 'Copied';

  @override
  String get settingsStorageWaiting => 'Waiting';

  @override
  String get settingsStorageLastCopy => 'Last copy';

  @override
  String get settingsStorageNotYet => 'Not yet';

  @override
  String get settingsStorageProblem => 'Problem';

  @override
  String get settingsStorageRetrying => 'Retrying every 30 seconds';

  @override
  String get settingsStorageDisk => 'Free space';

  @override
  String settingsStorageDiskOf(String total) {
    return 'of $total on the hub';
  }

  @override
  String get settingsStorageClipsSize => 'Clips on the hub';

  @override
  String get settingsStoragePaused => 'Recording paused';

  @override
  String get settingsStoragePausedHelper => 'The hub\'s disk is full';

  @override
  String get settingsStorageWhenFull => 'When the disk is full';

  @override
  String get settingsStorageDeleteOldest => 'Delete oldest';

  @override
  String get settingsStorageStopRecording => 'Stop recording';

  @override
  String get settingsStorageKeepFree => 'Keep free';

  @override
  String settingsStoragePercent(int n) {
    return '$n%';
  }

  @override
  String get settingsStorageNeverSaved => 'Saved clips are never deleted';

  @override
  String get settingsHomeAwayNow => 'Right now';

  @override
  String get settingsHomeAwayPresence => 'Presence';

  @override
  String get settingsHomeAwayShare => 'Share this phone';

  @override
  String get settingsHomeAwayShareHelper => 'Uses your home Wi-Fi';

  @override
  String get settingsHomeAwayLocation => 'Notice when I leave';

  @override
  String get settingsHomeAwayLocationHelper =>
      'Uses location, even when closed';

  @override
  String get settingsHomeAwayNotHome => 'Turn this on at home';

  @override
  String get settingsHomeAwayLocationDenied => 'Allow location all the time';

  @override
  String get settingsHomeAwayOpenSettings => 'Settings';

  @override
  String get settingsHomeAwayLocationOff => 'Turn on location accuracy';

  @override
  String get settingsLocationDisclosureTitle => 'Use location in background?';

  @override
  String get settingsLocationDisclosureBody =>
      'Camstead uses your location to switch Home and Away, even when the app is closed or not in use.';

  @override
  String get settingsLocationDisclosureKept => 'Only home or away is sent';

  @override
  String get settingsLocationDisclosureOff => 'Turn it off here anytime';

  @override
  String get settingsLocationDisclosureNotNow => 'Not now';

  @override
  String get settingsHomeAwayHousehold => 'Follow the household';

  @override
  String get settingsHomeAwayHouseholdHelper => 'Away when everyone has left';

  @override
  String get settingsHomeAwaySchedule => 'Schedule';

  @override
  String get settingsHomeAwayAddRule => 'Add rule';

  @override
  String get settingsHomeAwayNoRules => 'No rules yet';

  @override
  String get settingsHomeAwayTimeZone => 'Time zone';

  @override
  String get settingsHomeAwayUseZoneTitle => 'Use this device\'s zone?';

  @override
  String get settingsHomeAwayUseZone => 'Use it';

  @override
  String get settingsHomeAwayOwnerOnly => 'Only owners and admins change these';

  @override
  String get settingsHomeAwaySaved => 'Saved';

  @override
  String get settingsHomeAwayNewRule => 'New rule';

  @override
  String get settingsHomeAwayEditRule => 'Edit rule';

  @override
  String get settingsHomeAwaySwitchTo => 'Switch to';

  @override
  String get settingsHomeAwayDays => 'Days';

  @override
  String get settingsHomeAwayStarts => 'Starts';

  @override
  String get settingsHomeAwayEnds => 'Ends';

  @override
  String get settingsHomeAwayDeleteRule => 'Delete rule';

  @override
  String get settingsHomeAwayEveryDay => 'Every day';

  @override
  String get settingsHomeAwayWeekdays => 'Weekdays';

  @override
  String get settingsHomeAwayWeekends => 'Weekends';

  @override
  String settingsHomeAwayRange(String start, String end) {
    return '$start to $end';
  }

  @override
  String settingsHomeAwayNextDay(String time) {
    return '$time next day';
  }

  @override
  String get settingsPrivacy => 'Privacy policy';

  @override
  String get settingsTerms => 'Terms of service';

  @override
  String get settingsSupport => 'Support';

  @override
  String get settingsPhoneHubFootnote =>
      'Cameras run only while Camstead is open.';

  @override
  String get settingsPhoneForgetTitle => 'Remove phone setup?';

  @override
  String get settingsPhoneForgetHelper =>
      'Deletes this phone\'s cameras, passwords and clips';

  @override
  String get settingsPhoneForget => 'Remove';

  @override
  String get settingsMoveToHub => 'Add a hub';

  @override
  String get settingsMoveCameras => 'Move cameras';

  @override
  String settingsMoveCamerasLeft(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras still on this phone',
      one: '1 camera still on this phone',
    );
    return '$_temp0';
  }

  @override
  String get settingsUseAsHub => 'Use as hub';

  @override
  String get settingsUseAsHubTitle => 'Make this phone the hub?';

  @override
  String get settingsUseAsHubHelper => 'Keep it plugged in at home.';

  @override
  String get settingsUseAsHubOffTitle => 'Stop using as hub?';

  @override
  String get settingsUseAsHubOffHelper => 'Other phones lose these cameras.';

  @override
  String get settingsUseAsHubDone => 'This phone is the hub';

  @override
  String get settingsUseAsHubFootnote =>
      'Keep this phone plugged in and on Wi-Fi.';

  @override
  String get settingsTurnOn => 'Turn on';

  @override
  String get settingsTurnOff => 'Turn off';

  @override
  String get settingsOn => 'On';

  @override
  String get settingsOff => 'Off';

  @override
  String get settingsBattery => 'Battery';

  @override
  String get settingsBatteryUnrestricted => 'Unrestricted';

  @override
  String get settingsBatteryOptimized => 'Optimized';

  @override
  String get settingsAwayAlerts => 'Away alerts';

  @override
  String get settingsAwayAlertsTitle => 'Send away alerts?';

  @override
  String get settingsAwayAlertsHelper =>
      'Cameras send them through Camstead cloud.';

  @override
  String get settingsAwayAlertsOn => 'Away alerts are on';

  @override
  String get settingsAwayAlertsHome => 'Paused at home';

  @override
  String get settingsAwayAlertsNoPhone => 'Allow notifications first';

  @override
  String get settingsAwayAlertsFailed => 'Trying again';

  @override
  String get settingsAwayAlertsUnsupported => 'These cameras can\'t send them';

  @override
  String get settingsQuietHours => 'Quiet hours';

  @override
  String get settingsQuietHoursHelper => 'No alerts at these times';

  @override
  String get settingsRingSound => 'Ring sound';

  @override
  String get settingsRingSoundHelper => 'On this phone only';

  @override
  String get settingsRingSoundDefault => 'Default';

  @override
  String get settingsRingSoundChoose => 'Choose file';

  @override
  String get settingsRingSoundPlay => 'Play';

  @override
  String get settingsRingSoundStop => 'Stop';

  @override
  String settingsRingSoundTrimmed(int seconds) {
    return 'Rings with its first $seconds seconds';
  }

  @override
  String get settingsRingSoundUnsupported => 'Can\'t play this file';

  @override
  String get settingsRingSoundFailed => 'Couldn\'t use this file';

  @override
  String get shareDeviceCanSee => 'Can see';

  @override
  String get shareDeviceLive => 'Live view';

  @override
  String get shareDeviceLiveHint => 'Watch, pan and talk';

  @override
  String get shareDeviceHistory => 'History';

  @override
  String get shareDeviceHistoryHint => 'Clips, events and alerts';

  @override
  String get shareDeviceLiveOnly => 'Live only';

  @override
  String get shareDeviceHistoryOnly => 'History only';

  @override
  String get shareDeviceLiveOnlyHelper => 'No clips, events or alerts for them';

  @override
  String get shareDeviceHistoryOnlyHelper =>
      'No live view or doorbell rings for them';

  @override
  String get shareDeviceDay => '24 hours';

  @override
  String get shareDeviceWeek => 'A week';

  @override
  String get shareDevicePickDate => 'Pick date';

  @override
  String get shareDeviceEndsHelper => 'Their access ends by itself';

  @override
  String get shareDeviceLastSeen => 'Last seen';

  @override
  String get shareDeviceNotYet => 'Not yet';

  @override
  String get shareDevicePaired => 'Paired';

  @override
  String get shareDeviceWatching => 'Watching now';

  @override
  String get shareDeviceWatchingNow => 'Watching now';

  @override
  String get shareDeviceLiveOff => 'Live view is off';

  @override
  String get shareDeviceLiveOffHelper =>
      'The hub\'s owner turned it off for you';

  @override
  String get shareDeviceHistoryOff => 'History is off';

  @override
  String get shareDeviceHistoryOffHelper =>
      'The hub\'s owner turned it off for you';

  @override
  String get shareDeviceErrorLiveOff => 'Live view is off for this device';

  @override
  String get shareDeviceErrorHistoryOff => 'History is off for this device';

  @override
  String get shareDeviceNeedsOne => 'Allow live view or history';

  @override
  String get sharingRoleOwner => 'Owner';

  @override
  String get sharingRoleAdmin => 'Admin';

  @override
  String get sharingRoleMember => 'Member';

  @override
  String get sharingRoleViewer => 'Viewer';

  @override
  String get sharingRoleGuest => 'Guest';

  @override
  String get sharingRoleOwnerHelper => 'Everything, including people';

  @override
  String get sharingRoleAdminHelper => 'Cameras, people and settings';

  @override
  String get sharingRoleMemberHelper => 'Watch and control cameras';

  @override
  String get sharingRoleViewerHelper => 'Watch only';

  @override
  String get sharingRoleGuestHelper => 'Watch, for a set time';

  @override
  String get sharingRole => 'Role';

  @override
  String get sharingCameras => 'Cameras';

  @override
  String get sharingGroups => 'Groups';

  @override
  String get sharingAllCameras => 'All cameras';

  @override
  String get sharingAllCamerasHelper => 'Including ones added later';

  @override
  String get sharingPickHelper => 'A group shares cameras added later';

  @override
  String get sharingNothingPicked => 'Pick at least one camera';

  @override
  String get sharingChooseCameras => 'Choose cameras';

  @override
  String sharingScopeCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cameras',
      one: '1 camera',
      zero: 'No cameras',
    );
    return '$_temp0';
  }

  @override
  String get sharingGuest => 'Guest access';

  @override
  String get sharingGuestEnds => 'Ends';

  @override
  String get sharingGuestHours => 'Set hours';

  @override
  String get sharingGuestHoursHelper => 'Only on these days and times';

  @override
  String get sharingGuestDays => 'Days';

  @override
  String get sharingGuestFrom => 'From';

  @override
  String get sharingGuestTo => 'To';

  @override
  String sharingGuestUntil(String date) {
    return 'Until $date';
  }

  @override
  String get sharingInvite => 'Invite';

  @override
  String get sharingInviteTitle => 'Invite someone';

  @override
  String get sharingInviteLasts => 'Link works for';

  @override
  String get sharingLastsHour => '1 hour';

  @override
  String get sharingLastsDay => '1 day';

  @override
  String get sharingLastsWeek => '7 days';

  @override
  String get sharingInviteCreate => 'Create link';

  @override
  String get sharingInviteScan => 'Scan it, or send the link';

  @override
  String sharingInviteExpires(String time) {
    return 'Works once, until $time';
  }

  @override
  String get sharingInviteAnother => 'New link';

  @override
  String get sharingPeople => 'People';

  @override
  String get sharingYou => 'You';

  @override
  String get sharingOutsideHours => 'Outside hours';

  @override
  String get sharingSave => 'Save';

  @override
  String get sharingSaved => 'Access saved';

  @override
  String get sharingRemove => 'Remove';

  @override
  String sharingRemoveTitle(String name) {
    return 'Remove $name?';
  }

  @override
  String get sharingRemoveHelper => 'Their device loses access at once';

  @override
  String get sharingMakeOwner => 'Make owner';

  @override
  String sharingMakeOwnerTitle(String name) {
    return 'Make $name the owner?';
  }

  @override
  String get sharingMakeOwnerHelper => 'You\'ll stay as an admin';

  @override
  String get sharingOwnerChanged => 'Ownership handed over';

  @override
  String get sharingGroupsTitle => 'Groups';

  @override
  String get sharingGroupsEmpty => 'No groups yet';

  @override
  String get sharingGroupsEmptyHelper => 'Group cameras to share them together';

  @override
  String get sharingNewGroup => 'New group';

  @override
  String get sharingEditGroup => 'Edit group';

  @override
  String get sharingGroupName => 'Name';

  @override
  String get sharingGroupNameHint => 'Outside';

  @override
  String get sharingDeleteGroup => 'Delete group';

  @override
  String sharingDeleteGroupTitle(String name) {
    return 'Delete $name?';
  }

  @override
  String get sharingDeleteGroupHelper =>
      'Its cameras stay. Sharing through it ends';

  @override
  String get sharingGroupSaved => 'Group saved';

  @override
  String get sharingGroupDeleted => 'Group deleted';

  @override
  String get sharingNameTaken => 'That name is taken';

  @override
  String get sharingOtherCameras => 'Other cameras';

  @override
  String sharingBackAt(String time) {
    return 'Back at $time';
  }

  @override
  String get sharingBackAtHelper => 'Your access starts again then';

  @override
  String get sharingPaused => 'Access paused';

  @override
  String get sharingPausedHelper => 'Ask the owner for more time';

  @override
  String simplisafePasswordOnPage(String maker) {
    return 'Your password goes only to $maker';
  }

  @override
  String get simplisafeConsentTitle => 'Sign in on a computer';

  @override
  String get simplisafeConsentLine =>
      'Open the link there, then paste where it ends';

  @override
  String get simplisafeShare => 'Share link';

  @override
  String get simplisafeCopy => 'Copy link';

  @override
  String get simplisafeCopied => 'Link copied';

  @override
  String get simplisafePlanNote => 'No SimpliSafe plan needed for live view';

  @override
  String get sirenTitle => 'Siren';

  @override
  String get sirenHint => 'Alarms, volume and schedule';

  @override
  String get sirenUnsupported => 'This camera has no siren';

  @override
  String get sirenAlarm => 'Sound on alarms';

  @override
  String get sirenAlarmHint => 'When a detection below happens';

  @override
  String get sirenVolume => 'Volume';

  @override
  String get sirenVolumeHint => 'Also the speaker\'s volume';

  @override
  String get sirenPlays => 'Plays';

  @override
  String sirenPlaysValue(int n) {
    String _temp0 = intl.Intl.pluralLogic(
      n,
      locale: localeName,
      other: '$n times',
      one: 'Once',
    );
    return '$_temp0';
  }

  @override
  String get sirenPlaysHint => 'When sounded from this app';

  @override
  String get sirenWhen => 'When it sounds';

  @override
  String get sirenAlways => 'Always';

  @override
  String get sirenNever => 'Never';

  @override
  String sirenHours(int n) {
    return '$n h a week';
  }

  @override
  String get sirenNoAlarms => 'No alarm settings on this camera';

  @override
  String sirenScheduleTitle(String kind) {
    return '$kind alarm hours';
  }

  @override
  String get sirenScheduleHelper => 'Tap or drag the hours';

  @override
  String get sirenScheduleAll => 'All';

  @override
  String get sirenScheduleNone => 'None';

  @override
  String get sirenSaved => 'Saved';

  @override
  String get sirenChanged => 'Changed elsewhere. Showing the latest';

  @override
  String get sirenSilent => 'Nothing plays while you change these';

  @override
  String get smartLinkingAddTrigger => 'Add trigger';

  @override
  String get smartLinkingAnyOf => 'Any of';

  @override
  String get smartLinkingAllOf => 'All of';

  @override
  String get smartLinkingAnyHint => 'Any one of them runs it';

  @override
  String get smartLinkingAllHint => 'Each of them, close together';

  @override
  String get smartLinkingWithin => 'Within';

  @override
  String get smartLinkingInOrder => 'In order';

  @override
  String get smartLinkingInOrderHint => 'Each after the one before';

  @override
  String get smartLinkingFirst => 'First';

  @override
  String get smartLinkingThen => 'Then';

  @override
  String get smartLinkingTriggerTitle => 'Trigger';

  @override
  String get smartLinkingRemove => 'Remove';

  @override
  String smartLinkingSummaryAny(String list) {
    return 'Any of: $list';
  }

  @override
  String smartLinkingSummaryAll(String within, String list) {
    return 'All within $within: $list';
  }

  @override
  String smartLinkingSummaryInOrder(String within, String list) {
    return 'In order within $within: $list';
  }

  @override
  String get smartLinkingAddCondition => 'Add condition';

  @override
  String get smartLinkingConditionTitle => 'Another camera';

  @override
  String get smartLinkingConditionHint => 'Only while it\'s in this state';

  @override
  String get smartLinkingState => 'Is';

  @override
  String get smartLinkingSaw => 'Saw';

  @override
  String get smartLinkingLately => 'In the last';

  @override
  String get smartLinkingStatePrivacyOn => 'Privacy on';

  @override
  String get smartLinkingStatePrivacyOff => 'Privacy off';

  @override
  String get smartLinkingStateOnline => 'Online';

  @override
  String get smartLinkingStateOffline => 'Offline';

  @override
  String get smartLinkingStateSeen => 'Saw';

  @override
  String get smartLinkingStateNotSeen => 'Didn\'t see';

  @override
  String get smartLinkingStateOther => 'Other state';

  @override
  String smartLinkingCondPrivacyOn(String camera) {
    return '$camera: privacy on';
  }

  @override
  String smartLinkingCondPrivacyOff(String camera) {
    return '$camera: privacy off';
  }

  @override
  String smartLinkingCondOnline(String camera) {
    return '$camera online';
  }

  @override
  String smartLinkingCondOffline(String camera) {
    return '$camera offline';
  }

  @override
  String smartLinkingCondSeen(String camera, String what, String within) {
    return '$camera saw $what in the last $within';
  }

  @override
  String smartLinkingCondNotSeen(String camera, String what, String within) {
    return '$camera saw no $what in the last $within';
  }

  @override
  String smartLinkingCondOther(String camera) {
    return '$camera: other state';
  }

  @override
  String get smartLinkingNeedCondition => 'Pick what the camera saw';

  @override
  String get smartLinkingTemplateWalksUp => 'Someone walks up';

  @override
  String get smartLinkingTemplateWalksUpHint => 'Front then back camera';

  @override
  String get smartLinkingTemplateCover => 'Cover a camera';

  @override
  String get smartLinkingTemplateCoverHint =>
      'Motion while a camera is offline';

  @override
  String get smartLinkingTemplatePrivate => 'Inside is private';

  @override
  String get smartLinkingTemplatePrivateHint =>
      'People outside while inside is private';

  @override
  String get soundAlertsTitle => 'Sound alerts';

  @override
  String get soundAlertsHint => 'Loud sounds and crying';

  @override
  String get soundAlertsLoud => 'Loud sounds';

  @override
  String get soundAlertsLoudHint => 'Well above the room\'s usual quiet';

  @override
  String get soundAlertsCry => 'Crying';

  @override
  String get soundAlertsCryHint => 'A baby, or anyone, crying';

  @override
  String get soundAlertsSensitivity => 'Sensitivity';

  @override
  String get soundAlertsSensitivityHint => 'Higher hears softer sounds';

  @override
  String get soundAlertsPrivate => 'Heard by your hub, never kept';

  @override
  String get soundAlertsOnDemand => 'Not for battery cameras';

  @override
  String get soundAlertsNoVideo => 'No video to listen to';

  @override
  String get soundAlertsCrySlow => 'This hub is too slow for crying';

  @override
  String get soundAlertsCryNoModel => 'This hub can\'t hear crying';

  @override
  String get soundAlertsCryFailed => 'Crying detection didn\'t start';

  @override
  String get soundAlertsUpdateHub => 'Update your hub first';

  @override
  String get soundAlertsSaved => 'Saved';

  @override
  String soundAlertsActivityLoudOn(String subject) {
    return 'Loud sound alerts on for $subject';
  }

  @override
  String soundAlertsActivityLoudOff(String subject) {
    return 'Loud sound alerts off for $subject';
  }

  @override
  String soundAlertsActivityCryOn(String subject) {
    return 'Crying alerts on for $subject';
  }

  @override
  String soundAlertsActivityCryOff(String subject) {
    return 'Crying alerts off for $subject';
  }

  @override
  String get soundsTitle => 'Sounds';

  @override
  String get soundsHint => 'Volumes, chimes and tunes';

  @override
  String get soundsUnsupported => 'No sound settings on this camera';

  @override
  String get soundsVolumes => 'Volume';

  @override
  String get soundsVolumeSpeaker => 'Speaker';

  @override
  String get soundsVolumeTalk => 'Talk';

  @override
  String get soundsVolumeDoorbell => 'Doorbell';

  @override
  String get soundsVolumeAlarm => 'Home Hub alarm';

  @override
  String get soundsVolumeMessage => 'Home Hub prompts';

  @override
  String get soundsDoorbellButton => 'Button sound';

  @override
  String get soundsDoorbellButtonHint => 'Plays when someone presses it';

  @override
  String get soundsTunes => 'Home Hub tunes';

  @override
  String get soundsEventAlarm => 'Alarms';

  @override
  String get soundsEventVisitor => 'Doorbell presses';

  @override
  String get soundsTuneAlarm => 'Alarm';

  @override
  String get soundsTuneCitybird => 'City bird';

  @override
  String get soundsTuneOriginaltune => 'Original tune';

  @override
  String get soundsTunePianokey => 'Piano key';

  @override
  String get soundsTuneLoop => 'Loop';

  @override
  String get soundsTuneAttraction => 'Attraction';

  @override
  String get soundsTuneHophop => 'Hop hop';

  @override
  String get soundsTuneGoodday => 'Good day';

  @override
  String get soundsTuneOperetta => 'Operetta';

  @override
  String get soundsTuneMoonlight => 'Moonlight';

  @override
  String get soundsTuneWaybackhome => 'Way back home';

  @override
  String get soundsTuneOff => 'Off';

  @override
  String get soundsChimeVolume => 'Volume';

  @override
  String get soundsChimeLight => 'Light';

  @override
  String get soundsChimeOffline => 'Offline';

  @override
  String get soundsChimeOfflineHint => 'Changes when it\'s back online';

  @override
  String get soundsSilent => 'Nothing plays while you change these';

  @override
  String get soundsSaved => 'Saved';

  @override
  String get soundsChanged => 'Changed elsewhere. Showing the latest';

  @override
  String termsLine(String button, String terms) {
    return 'By tapping $button, you agree to the $terms.';
  }

  @override
  String get termsLinkTerms => 'Terms of Service';

  @override
  String termsPrivacyLine(String policy) {
    return 'How we use your data: $policy.';
  }

  @override
  String get termsLinkPrivacy => 'Privacy Policy';

  @override
  String get termsAgree => 'Agree';

  @override
  String get termsNotNow => 'Not now';

  @override
  String get termsFirstTitle => 'Before you start';

  @override
  String get termsUpdatedTitle => 'We\'ve updated our terms';

  @override
  String get timeP2pHubTitle => 'Camera time';

  @override
  String get timeP2pSync => 'Cameras follow the hub';

  @override
  String get timeP2pSyncPhone => 'Cameras follow this phone';

  @override
  String get timeP2pSyncHint => 'Time zone, summer time and clock';

  @override
  String get timeP2pZone => 'Hub time zone';

  @override
  String get timeP2pZoneUnset => 'Not set';

  @override
  String get timeP2pZoneUnsetHint => 'Needed for cameras\' zones';

  @override
  String get timeP2pCameras => 'Cameras';

  @override
  String get timeP2pFootnote => 'Checked when a camera comes online and daily';

  @override
  String get timeP2pOffFootnote => 'Cameras keep the time they have';

  @override
  String get timeP2pSaved => 'Camera time saved';

  @override
  String get timeP2pInStep => 'On time';

  @override
  String get timeP2pNearest => 'Nearest offset';

  @override
  String get timeP2pPending => 'Not checked yet';

  @override
  String get timeP2pNoZone => 'Clock only';

  @override
  String get timeP2pFailed => 'Not checked';

  @override
  String get timeP2pUnsupported => 'Can\'t set here';

  @override
  String get timeP2pReasonNoDst => 'No summer time setting';

  @override
  String get timeP2pReasonDstStep => 'Odd summer time step';

  @override
  String get timeP2pReasonOffsetRange => 'Zone out of its range';

  @override
  String get timeP2pReasonIrregular => 'Irregular this year';

  @override
  String get timeP2pErrorOffline => 'No answer, retrying';

  @override
  String get timeP2pErrorBusy => 'Busy, retrying';

  @override
  String get timeP2pErrorOther => 'Refused, retrying';

  @override
  String get timeP2pFollows => 'Follows your hub\'s time zone';

  @override
  String get timeP2pFollowsPhone => 'Follows this phone\'s time zone';

  @override
  String get timeP2pFollowsNearest => 'Nearest offset, no summer time';

  @override
  String get timeP2pFollowsHub =>
      'It follows the hub. Change it in Camera time';

  @override
  String get timeP2pFollowsHubPhone => 'It follows this phone\'s time zone';

  @override
  String get timeP2pCloud => 'Reolink cloud connection';

  @override
  String get timeP2pCloudHint => 'Off: Reolink\'s app at home only';

  @override
  String get timeP2pCloudFootnote => 'Off is safer';

  @override
  String get timeP2pCloudOnTitle => 'Turn on Reolink cloud?';

  @override
  String get timeP2pCloudOnHelper =>
      'Reolink\'s servers can then reach this camera';

  @override
  String get timeP2pCloudOnAction => 'Turn on';

  @override
  String get timeP2pSecureCloud => 'Turn off Reolink cloud';

  @override
  String get timeP2pSecureCloudHint => 'Reolink\'s app then works only at home';

  @override
  String get timeP2pSecureCloudDone => 'Reolink cloud off';

  @override
  String get timeP2pActivityOn => 'Cameras follow the hub\'s time';

  @override
  String get timeP2pActivityOnPhone => 'Cameras follow this phone\'s time';

  @override
  String get timeP2pActivityOff => 'Cameras keep their own time';

  @override
  String timeP2pActivityZone(String zone) {
    return 'Hub time zone: $zone';
  }

  @override
  String timeP2pActivityZonePhone(String zone) {
    return 'Time zone: $zone';
  }

  @override
  String get timelapseTitle => 'Time lapse';

  @override
  String get timelapseSettingsHint => 'Hours in a few seconds';

  @override
  String get timelapseUnavailable => 'Not on battery cameras';

  @override
  String get timelapseClip => 'Time lapse';

  @override
  String get timelapseRunning => 'Taking a time lapse';

  @override
  String get timelapseIdle => 'Not running';

  @override
  String get timelapseWaiting => 'Waiting for video';

  @override
  String timelapseFrames(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$countString frames',
      one: '1 frame',
    );
    return '$_temp0';
  }

  @override
  String timelapseEnds(String time) {
    return 'Ends $time';
  }

  @override
  String timelapseNext(String time) {
    return 'Next at $time';
  }

  @override
  String timelapseSummary(String frames, String length) {
    return '$frames · plays $length';
  }

  @override
  String get timelapseStart => 'Start';

  @override
  String get timelapseStop => 'Stop';

  @override
  String get timelapseEvery => 'One frame every';

  @override
  String get timelapseFor => 'For';

  @override
  String get timelapsePlayback => 'Plays at';

  @override
  String get timelapseVideo => 'Video';

  @override
  String get timelapseDaily => 'Every day';

  @override
  String get timelapseDailyHint => 'Starts on its own';

  @override
  String get timelapseStartsAt => 'Starts at';

  @override
  String get timelapseSingleStream => 'Pauses while someone watches HD';

  @override
  String get timelapsePhoneNote => 'Runs only while Camstead is open';

  @override
  String timelapseSeconds(int count) {
    return '$count s';
  }

  @override
  String timelapseMinutes(int count) {
    return '$count min';
  }

  @override
  String timelapseHours(int count) {
    return '$count h';
  }

  @override
  String timelapseDays(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count days',
      one: '1 day',
    );
    return '$_temp0';
  }

  @override
  String timelapseFps(int count) {
    return '$count fps';
  }

  @override
  String get timelineHub => 'Hub';

  @override
  String get timelinePhone => 'This phone';

  @override
  String get timelineCard => 'Card';

  @override
  String get timelineCloud => 'Cloud';

  @override
  String get timelineEvents => 'Events';

  @override
  String get timelineGap => 'No video';

  @override
  String get timelineManual => 'Recording';

  @override
  String get timelineEventClip => 'Event clip';

  @override
  String get timelinePlayer => 'Video';

  @override
  String get timelineTapToPlay => 'Tap the day to play';

  @override
  String get timelineReadingCard => 'Reading the card…';

  @override
  String get timelineCardUnavailable => 'Card not reachable now';

  @override
  String get timelineCloudUnavailable => 'Cloud not reachable now';

  @override
  String get timelineNothing => 'Nothing recorded this day';

  @override
  String get timelineNothingHelper => 'Record 24/7 in camera settings';

  @override
  String get timelineNow => 'now';

  @override
  String get timelineNoCameras => 'No cameras yet';

  @override
  String get timelineBySource => 'By source';

  @override
  String get timelineOneTrack => 'One track';

  @override
  String get tuyaSignInTitle => 'Your Tuya project';

  @override
  String get tuyaLinkLine => 'Link Smart Life to it in Tuya\'s console';

  @override
  String get tuyaOnvifNote => 'Works on your Wi-Fi without the app\'s cloud';

  @override
  String get tuyaAccessId => 'Access ID';

  @override
  String get tuyaAccessSecret => 'Access Secret';

  @override
  String get tuyaSecretKept => 'Kept on your hub to sign requests to Tuya';

  @override
  String get tuyaSecretKeptPhone =>
      'Kept on this phone to sign requests to Tuya';

  @override
  String get tuyaConnect => 'Connect';

  @override
  String get tuyaAccessIdMissing => 'Enter the Access ID';

  @override
  String get tuyaSecretMissing => 'Enter the Access Secret';

  @override
  String get tuyaRefused => 'Access ID or Secret is wrong';

  @override
  String get tuyaNoCameras => 'No cameras linked to this project';

  @override
  String get tuyaCloudVideoNote => 'Uses your Tuya project\'s video service';

  @override
  String get verkadaSignInTitle => 'Your Verkada organization';

  @override
  String get verkadaKeyLine => 'An org admin makes the key in Command';

  @override
  String get verkadaPermissionsNote => 'Give it Cameras and Streaming access';

  @override
  String get verkadaOrgId => 'Organization ID';

  @override
  String get verkadaOrgIdHelper => 'At the top of Command\'s API Keys page';

  @override
  String get verkadaApiKey => 'API key';

  @override
  String get verkadaKeyKept => 'Kept on your hub, sent only to Verkada';

  @override
  String get verkadaKeyKeptPhone => 'Kept on this phone, sent only to Verkada';

  @override
  String get verkadaConnect => 'Connect';

  @override
  String get verkadaOrgIdMissing => 'Enter the Organization ID';

  @override
  String get verkadaKeyMissing => 'Enter the API key';

  @override
  String get verkadaRefused => 'Verkada refused this key';

  @override
  String get verkadaNoCameras => 'This key reaches no cameras';

  @override
  String get verkadaCloudVideoNote => 'Needs the key\'s Streaming access';

  @override
  String get vivintVideoLocal => 'Video stays on your home network';

  @override
  String get vivintCodeApp => 'Enter the code from your authenticator app';

  @override
  String get vivintNoCameras => 'No cameras in this Vivint account';

  @override
  String get wyzeKeyId => 'Key ID';

  @override
  String get wyzeKeyIdHelper => 'From developer-api-console.wyze.com';

  @override
  String get wyzeApiKey => 'API key';

  @override
  String get wyzeApiKeyHelper => 'Sent only to Wyze, never kept';

  @override
  String get wyzeKeyMissing => 'Add the key ID and API key';

  @override
  String get wyzeRtspNote => 'Works on your Wi-Fi without the app\'s cloud';

  @override
  String get wyzeCodeFromApp => 'Use the code in your authenticator app';

  @override
  String get wyzePlanNote => 'Wyze\'s plans may limit this';

  @override
  String get xprotectUser => 'XProtect user';

  @override
  String get xprotectUserHelper => 'A Windows user as DOMAIN\\name';
}
