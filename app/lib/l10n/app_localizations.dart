import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:intl/intl.dart' as intl;

import 'app_localizations_en.dart';

// ignore_for_file: type=lint

/// Callers can lookup localized strings with an instance of AppLocalizations
/// returned by `AppLocalizations.of(context)`.
///
/// Applications need to include `AppLocalizations.delegate()` in their app's
/// `localizationDelegates` list, and the locales they support in the app's
/// `supportedLocales` list. For example:
///
/// ```dart
/// import 'l10n/app_localizations.dart';
///
/// return MaterialApp(
///   localizationsDelegates: AppLocalizations.localizationsDelegates,
///   supportedLocales: AppLocalizations.supportedLocales,
///   home: MyApplicationHome(),
/// );
/// ```
///
/// ## Update pubspec.yaml
///
/// Please make sure to update your pubspec.yaml to include the following
/// packages:
///
/// ```yaml
/// dependencies:
///   # Internationalization support.
///   flutter_localizations:
///     sdk: flutter
///   intl: any # Use the pinned version from flutter_localizations
///
///   # Rest of dependencies
/// ```
///
/// ## iOS Applications
///
/// iOS applications define key application metadata, including supported
/// locales, in an Info.plist file that is built into the application bundle.
/// To configure the locales supported by your app, you’ll need to edit this
/// file.
///
/// First, open your project’s ios/Runner.xcworkspace Xcode workspace file.
/// Then, in the Project Navigator, open the Info.plist file under the Runner
/// project’s Runner folder.
///
/// Next, select the Information Property List item, select Add Item from the
/// Editor menu, then select Localizations from the pop-up menu.
///
/// Select and expand the newly-created Localizations item then, for each
/// locale your application supports, add a new item and select the locale
/// you wish to add from the pop-up menu in the Value field. This list should
/// be consistent with the languages listed in the AppLocalizations.supportedLocales
/// property.
abstract class AppLocalizations {
  AppLocalizations(String locale)
    : localeName = intl.Intl.canonicalizedLocale(locale.toString());

  final String localeName;

  static AppLocalizations of(BuildContext context) {
    return Localizations.of<AppLocalizations>(context, AppLocalizations)!;
  }

  static const LocalizationsDelegate<AppLocalizations> delegate =
      _AppLocalizationsDelegate();

  /// A list of this localizations delegate along with the default localizations
  /// delegates.
  ///
  /// Returns a list of localizations delegates containing this delegate along with
  /// GlobalMaterialLocalizations.delegate, GlobalCupertinoLocalizations.delegate,
  /// and GlobalWidgetsLocalizations.delegate.
  ///
  /// Additional delegates can be added by appending to this list in
  /// MaterialApp. This list does not have to be used at all if a custom list
  /// of delegates is preferred or required.
  static const List<LocalizationsDelegate<dynamic>> localizationsDelegates =
      <LocalizationsDelegate<dynamic>>[
        delegate,
        GlobalMaterialLocalizations.delegate,
        GlobalCupertinoLocalizations.delegate,
        GlobalWidgetsLocalizations.delegate,
      ];

  /// A list of this localizations delegate's supported locales.
  static const List<Locale> supportedLocales = <Locale>[Locale('en')];

  /// No description provided for @accountTitle.
  ///
  /// In en, this message translates to:
  /// **'Account'**
  String get accountTitle;

  /// No description provided for @accountSignIn.
  ///
  /// In en, this message translates to:
  /// **'Sign in'**
  String get accountSignIn;

  /// No description provided for @accountHeadline.
  ///
  /// In en, this message translates to:
  /// **'Your Camstead account'**
  String get accountHeadline;

  /// No description provided for @accountHelper.
  ///
  /// In en, this message translates to:
  /// **'Optional. You don\'t need one at home.'**
  String get accountHelper;

  /// No description provided for @accountContinueApple.
  ///
  /// In en, this message translates to:
  /// **'Continue with Apple'**
  String get accountContinueApple;

  /// No description provided for @accountContinueGoogle.
  ///
  /// In en, this message translates to:
  /// **'Continue with Google'**
  String get accountContinueGoogle;

  /// ADR 0111: a computer's Apple or Google sign-in waits on Camstead cloud's page in the browser
  ///
  /// In en, this message translates to:
  /// **'Finish in your browser'**
  String get accountBrowserWaitTitle;

  /// One line under accountBrowserWaitTitle while Google's sign-in waits
  ///
  /// In en, this message translates to:
  /// **'Sign in with Google there.'**
  String get accountBrowserWaitGoogle;

  /// One line under accountBrowserWaitTitle while Apple's sign-in waits
  ///
  /// In en, this message translates to:
  /// **'Sign in with Apple there.'**
  String get accountBrowserWaitApple;

  /// A toast: the browser sign-in couldn't start (no browser opened, or no port to listen on)
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t open your browser.'**
  String get accountBrowserFailed;

  /// No description provided for @accountContinueEmail.
  ///
  /// In en, this message translates to:
  /// **'Continue with email'**
  String get accountContinueEmail;

  /// No description provided for @accountEmailTitle.
  ///
  /// In en, this message translates to:
  /// **'Sign in with email'**
  String get accountEmailTitle;

  /// No description provided for @accountEmailLabel.
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get accountEmailLabel;

  /// No description provided for @accountEmailHint.
  ///
  /// In en, this message translates to:
  /// **'you@example.com'**
  String get accountEmailHint;

  /// No description provided for @accountSendCode.
  ///
  /// In en, this message translates to:
  /// **'Send code'**
  String get accountSendCode;

  /// No description provided for @accountCodeTitle.
  ///
  /// In en, this message translates to:
  /// **'Check your email'**
  String get accountCodeTitle;

  /// No description provided for @accountCodeSent.
  ///
  /// In en, this message translates to:
  /// **'We sent a code to {email}.'**
  String accountCodeSent(String email);

  /// No description provided for @accountCodeLabel.
  ///
  /// In en, this message translates to:
  /// **'6-digit code'**
  String get accountCodeLabel;

  /// No description provided for @accountVerify.
  ///
  /// In en, this message translates to:
  /// **'Sign in'**
  String get accountVerify;

  /// No description provided for @accountResend.
  ///
  /// In en, this message translates to:
  /// **'Resend code'**
  String get accountResend;

  /// No description provided for @accountChangeEmail.
  ///
  /// In en, this message translates to:
  /// **'Change email'**
  String get accountChangeEmail;

  /// No description provided for @accountInvalidEmail.
  ///
  /// In en, this message translates to:
  /// **'Check the email address.'**
  String get accountInvalidEmail;

  /// No description provided for @accountInvalidCode.
  ///
  /// In en, this message translates to:
  /// **'That code didn\'t work.'**
  String get accountInvalidCode;

  /// No description provided for @accountSignInFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t sign in. Try again.'**
  String get accountSignInFailed;

  /// No description provided for @accountSignedIn.
  ///
  /// In en, this message translates to:
  /// **'Signed in'**
  String get accountSignedIn;

  /// No description provided for @accountSignedInWith.
  ///
  /// In en, this message translates to:
  /// **'Signed in with {provider}'**
  String accountSignedInWith(String provider);

  /// No description provided for @accountProviderApple.
  ///
  /// In en, this message translates to:
  /// **'Apple'**
  String get accountProviderApple;

  /// No description provided for @accountProviderGoogle.
  ///
  /// In en, this message translates to:
  /// **'Google'**
  String get accountProviderGoogle;

  /// No description provided for @accountProviderEmail.
  ///
  /// In en, this message translates to:
  /// **'email'**
  String get accountProviderEmail;

  /// No description provided for @accountDevices.
  ///
  /// In en, this message translates to:
  /// **'Signed-in devices'**
  String get accountDevices;

  /// No description provided for @accountDevicesFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t load your devices.'**
  String get accountDevicesFailed;

  /// No description provided for @accountDeviceUnknown.
  ///
  /// In en, this message translates to:
  /// **'Device'**
  String get accountDeviceUnknown;

  /// No description provided for @accountLastUsed.
  ///
  /// In en, this message translates to:
  /// **'Active {when}'**
  String accountLastUsed(String when);

  /// No description provided for @accountSignOut.
  ///
  /// In en, this message translates to:
  /// **'Sign out'**
  String get accountSignOut;

  /// No description provided for @accountSignedOut.
  ///
  /// In en, this message translates to:
  /// **'Signed out'**
  String get accountSignedOut;

  /// No description provided for @accountDeviceSignedOut.
  ///
  /// In en, this message translates to:
  /// **'Device signed out'**
  String get accountDeviceSignedOut;

  /// No description provided for @accountDelete.
  ///
  /// In en, this message translates to:
  /// **'Delete account'**
  String get accountDelete;

  /// No description provided for @accountDeleteTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete your account?'**
  String get accountDeleteTitle;

  /// No description provided for @accountDeleteHelper.
  ///
  /// In en, this message translates to:
  /// **'This can\'t be undone. Hubs and cameras stay.'**
  String get accountDeleteHelper;

  /// The delete sheet's helper while a plan bought through Stripe renews (ADR 0110): deleting the account doesn't cancel it
  ///
  /// In en, this message translates to:
  /// **'Cancel your plan first. Deleting doesn\'t stop it.'**
  String get accountDeleteRenews;

  /// No description provided for @accountDeleteConfirm.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get accountDeleteConfirm;

  /// No description provided for @accountDeleted.
  ///
  /// In en, this message translates to:
  /// **'Account deleted'**
  String get accountDeleted;

  /// No description provided for @accountDeleteFootnote.
  ///
  /// In en, this message translates to:
  /// **'Your hubs, cameras and clips stay.'**
  String get accountDeleteFootnote;

  /// No description provided for @accountSessionEnded.
  ///
  /// In en, this message translates to:
  /// **'Signed out of your account'**
  String get accountSessionEnded;

  /// No description provided for @accountOffline.
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach Camstead right now'**
  String get accountOffline;

  /// No description provided for @adminOwnerOnly.
  ///
  /// In en, this message translates to:
  /// **'Only the owner changes these'**
  String get adminOwnerOnly;

  /// No description provided for @adminUnsupported.
  ///
  /// In en, this message translates to:
  /// **'Not on this camera'**
  String get adminUnsupported;

  /// No description provided for @adminUsersTitle.
  ///
  /// In en, this message translates to:
  /// **'Users'**
  String get adminUsersTitle;

  /// No description provided for @adminUsersHint.
  ///
  /// In en, this message translates to:
  /// **'Who can sign in to the camera'**
  String get adminUsersHint;

  /// No description provided for @adminTimeTitle.
  ///
  /// In en, this message translates to:
  /// **'Time'**
  String get adminTimeTitle;

  /// No description provided for @adminTimeHint.
  ///
  /// In en, this message translates to:
  /// **'Time zone and clock'**
  String get adminTimeHint;

  /// No description provided for @adminFirmwareTitle.
  ///
  /// In en, this message translates to:
  /// **'Firmware'**
  String get adminFirmwareTitle;

  /// No description provided for @adminFirmwareHint.
  ///
  /// In en, this message translates to:
  /// **'Version and updates'**
  String get adminFirmwareHint;

  /// No description provided for @adminNetworkTitle.
  ///
  /// In en, this message translates to:
  /// **'Network'**
  String get adminNetworkTitle;

  /// No description provided for @adminNetworkHint.
  ///
  /// In en, this message translates to:
  /// **'Address, DNS and ports'**
  String get adminNetworkHint;

  /// No description provided for @adminRestartTitle.
  ///
  /// In en, this message translates to:
  /// **'Restart and reset'**
  String get adminRestartTitle;

  /// No description provided for @adminRestartHint.
  ///
  /// In en, this message translates to:
  /// **'Restart now or factory reset'**
  String get adminRestartHint;

  /// No description provided for @adminSecureTitle.
  ///
  /// In en, this message translates to:
  /// **'Secure this camera'**
  String get adminSecureTitle;

  /// No description provided for @adminSecureWhy.
  ///
  /// In en, this message translates to:
  /// **'No password: open to your Wi-Fi'**
  String get adminSecureWhy;

  /// Secure this camera, Phone only: only this app knows the new password, so after the app is deleted the camera needs a factory reset
  ///
  /// In en, this message translates to:
  /// **'Deleting the app means resetting the camera'**
  String get adminSecurePhoneNote;

  /// No description provided for @adminSecureAction.
  ///
  /// In en, this message translates to:
  /// **'Secure'**
  String get adminSecureAction;

  /// No description provided for @adminSecureDone.
  ///
  /// In en, this message translates to:
  /// **'Camera secured'**
  String get adminSecureDone;

  /// No description provided for @adminSecuredNote.
  ///
  /// In en, this message translates to:
  /// **'Only your hub knows its password'**
  String get adminSecuredNote;

  /// After Secure, Phone only: the password the app set is kept on this phone only
  ///
  /// In en, this message translates to:
  /// **'Only this phone knows its password'**
  String get adminSecuredNotePhone;

  /// No description provided for @adminSecureFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t set a new password'**
  String get adminSecureFailed;

  /// No description provided for @adminLevelAdmin.
  ///
  /// In en, this message translates to:
  /// **'Admin'**
  String get adminLevelAdmin;

  /// No description provided for @adminLevelGuest.
  ///
  /// In en, this message translates to:
  /// **'Guest'**
  String get adminLevelGuest;

  /// No description provided for @adminHubLogin.
  ///
  /// In en, this message translates to:
  /// **'The hub signs in with it'**
  String get adminHubLogin;

  /// Phone only: this camera user is the one the app signs in with
  ///
  /// In en, this message translates to:
  /// **'This phone signs in with it'**
  String get adminHubLoginPhone;

  /// No description provided for @adminOnlyAdmin.
  ///
  /// In en, this message translates to:
  /// **'The camera needs an admin'**
  String get adminOnlyAdmin;

  /// No description provided for @adminAddUser.
  ///
  /// In en, this message translates to:
  /// **'Add user'**
  String get adminAddUser;

  /// No description provided for @adminAddUserTitle.
  ///
  /// In en, this message translates to:
  /// **'New camera user'**
  String get adminAddUserTitle;

  /// No description provided for @adminUserName.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get adminUserName;

  /// No description provided for @adminPassword.
  ///
  /// In en, this message translates to:
  /// **'Password'**
  String get adminPassword;

  /// No description provided for @adminAddAction.
  ///
  /// In en, this message translates to:
  /// **'Add'**
  String get adminAddAction;

  /// No description provided for @adminUserAdded.
  ///
  /// In en, this message translates to:
  /// **'User added'**
  String get adminUserAdded;

  /// No description provided for @adminNewPassword.
  ///
  /// In en, this message translates to:
  /// **'New password'**
  String get adminNewPassword;

  /// No description provided for @adminPasswordTitle.
  ///
  /// In en, this message translates to:
  /// **'Password for {name}'**
  String adminPasswordTitle(String name);

  /// No description provided for @adminPasswordSaved.
  ///
  /// In en, this message translates to:
  /// **'Password changed'**
  String get adminPasswordSaved;

  /// No description provided for @adminDeleteUser.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get adminDeleteUser;

  /// No description provided for @adminDeleteUserTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete {name}?'**
  String adminDeleteUserTitle(String name);

  /// No description provided for @adminDeleteUserHelper.
  ///
  /// In en, this message translates to:
  /// **'They can\'t sign in to the camera any more'**
  String get adminDeleteUserHelper;

  /// No description provided for @adminUserDeleted.
  ///
  /// In en, this message translates to:
  /// **'User deleted'**
  String get adminUserDeleted;

  /// No description provided for @adminPasswordsHidden.
  ///
  /// In en, this message translates to:
  /// **'Passwords are never shown again'**
  String get adminPasswordsHidden;

  /// No description provided for @adminNameProblem.
  ///
  /// In en, this message translates to:
  /// **'Letters, digits, . _ or -, not in use'**
  String get adminNameProblem;

  /// No description provided for @adminPasswordProblem.
  ///
  /// In en, this message translates to:
  /// **'{min} to {max} characters, no spaces'**
  String adminPasswordProblem(int min, int max);

  /// No description provided for @adminClock.
  ///
  /// In en, this message translates to:
  /// **'Camera clock'**
  String get adminClock;

  /// No description provided for @adminClockRight.
  ///
  /// In en, this message translates to:
  /// **'On time'**
  String get adminClockRight;

  /// No description provided for @adminClockFast.
  ///
  /// In en, this message translates to:
  /// **'{n} fast'**
  String adminClockFast(String n);

  /// No description provided for @adminClockSlow.
  ///
  /// In en, this message translates to:
  /// **'{n} slow'**
  String adminClockSlow(String n);

  /// No description provided for @adminSyncClock.
  ///
  /// In en, this message translates to:
  /// **'Sync clock'**
  String get adminSyncClock;

  /// No description provided for @adminClockSynced.
  ///
  /// In en, this message translates to:
  /// **'Clock synced'**
  String get adminClockSynced;

  /// No description provided for @adminTimeZone.
  ///
  /// In en, this message translates to:
  /// **'Time zone'**
  String get adminTimeZone;

  /// No description provided for @adminZoneTitle.
  ///
  /// In en, this message translates to:
  /// **'Camera time zone'**
  String get adminZoneTitle;

  /// No description provided for @adminZoneThisPhone.
  ///
  /// In en, this message translates to:
  /// **'This device\'s'**
  String get adminZoneThisPhone;

  /// No description provided for @adminZoneThisPhoneHint.
  ///
  /// In en, this message translates to:
  /// **'{zone}, summer time included'**
  String adminZoneThisPhoneHint(String zone);

  /// No description provided for @adminZoneOffsets.
  ///
  /// In en, this message translates to:
  /// **'Or a fixed offset'**
  String get adminZoneOffsets;

  /// No description provided for @adminSummerTime.
  ///
  /// In en, this message translates to:
  /// **'Summer time'**
  String get adminSummerTime;

  /// No description provided for @adminSummerTimeRule.
  ///
  /// In en, this message translates to:
  /// **'{start} to {end}'**
  String adminSummerTimeRule(String start, String end);

  /// No description provided for @adminRuleWeek.
  ///
  /// In en, this message translates to:
  /// **'{n, select, 1{1st} 2{2nd} 3{3rd} 4{4th} other{last}}'**
  String adminRuleWeek(String n);

  /// No description provided for @adminDisplay.
  ///
  /// In en, this message translates to:
  /// **'On the picture'**
  String get adminDisplay;

  /// No description provided for @adminHourFormat.
  ///
  /// In en, this message translates to:
  /// **'Hours'**
  String get adminHourFormat;

  /// No description provided for @adminHours24.
  ///
  /// In en, this message translates to:
  /// **'24 h'**
  String get adminHours24;

  /// No description provided for @adminHours12.
  ///
  /// In en, this message translates to:
  /// **'12 h'**
  String get adminHours12;

  /// No description provided for @adminDateOrder.
  ///
  /// In en, this message translates to:
  /// **'Date'**
  String get adminDateOrder;

  /// No description provided for @adminTimeServer.
  ///
  /// In en, this message translates to:
  /// **'Time server'**
  String get adminTimeServer;

  /// No description provided for @adminTimeSaved.
  ///
  /// In en, this message translates to:
  /// **'Time saved'**
  String get adminTimeSaved;

  /// No description provided for @adminTimeChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed elsewhere. Showing the latest'**
  String get adminTimeChanged;

  /// No description provided for @adminVersion.
  ///
  /// In en, this message translates to:
  /// **'Version'**
  String get adminVersion;

  /// No description provided for @adminBuild.
  ///
  /// In en, this message translates to:
  /// **'Built'**
  String get adminBuild;

  /// No description provided for @adminHardware.
  ///
  /// In en, this message translates to:
  /// **'Hardware'**
  String get adminHardware;

  /// No description provided for @adminCheckOnline.
  ///
  /// In en, this message translates to:
  /// **'Check online'**
  String get adminCheckOnline;

  /// No description provided for @adminCheckWhy.
  ///
  /// In en, this message translates to:
  /// **'Asks Reolink\'s servers once'**
  String get adminCheckWhy;

  /// No description provided for @adminCheckedLatest.
  ///
  /// In en, this message translates to:
  /// **'Up to date'**
  String get adminCheckedLatest;

  /// No description provided for @adminCheckedAvailable.
  ///
  /// In en, this message translates to:
  /// **'Update available'**
  String get adminCheckedAvailable;

  /// No description provided for @adminCheckedVersion.
  ///
  /// In en, this message translates to:
  /// **'{version} available'**
  String adminCheckedVersion(String version);

  /// No description provided for @adminCheckedUnknown.
  ///
  /// In en, this message translates to:
  /// **'Reolink didn\'t answer'**
  String get adminCheckedUnknown;

  /// No description provided for @adminInstallFile.
  ///
  /// In en, this message translates to:
  /// **'Install a file'**
  String get adminInstallFile;

  /// No description provided for @adminInstallFileHint.
  ///
  /// In en, this message translates to:
  /// **'From reolink.com, for this model'**
  String get adminInstallFileHint;

  /// No description provided for @adminChooseFile.
  ///
  /// In en, this message translates to:
  /// **'Choose file'**
  String get adminChooseFile;

  /// No description provided for @adminInstallTitle.
  ///
  /// In en, this message translates to:
  /// **'Install this firmware?'**
  String get adminInstallTitle;

  /// No description provided for @adminInstallWarning.
  ///
  /// In en, this message translates to:
  /// **'Keep it powered. A wrong file can break it'**
  String get adminInstallWarning;

  /// No description provided for @adminInstallAction.
  ///
  /// In en, this message translates to:
  /// **'Install'**
  String get adminInstallAction;

  /// No description provided for @adminInstallSending.
  ///
  /// In en, this message translates to:
  /// **'Sending the file'**
  String get adminInstallSending;

  /// No description provided for @adminInstallInstalling.
  ///
  /// In en, this message translates to:
  /// **'Installing'**
  String get adminInstallInstalling;

  /// No description provided for @adminInstallFailed.
  ///
  /// In en, this message translates to:
  /// **'Not installed'**
  String get adminInstallFailed;

  /// No description provided for @adminInstallRestarts.
  ///
  /// In en, this message translates to:
  /// **'It restarts by itself when done'**
  String get adminInstallRestarts;

  /// No description provided for @adminInstallBadFile.
  ///
  /// In en, this message translates to:
  /// **'Not a firmware file for this camera'**
  String get adminInstallBadFile;

  /// No description provided for @adminInstallAtHome.
  ///
  /// In en, this message translates to:
  /// **'Install it on the home network'**
  String get adminInstallAtHome;

  /// No description provided for @adminRestartNow.
  ///
  /// In en, this message translates to:
  /// **'Restart now'**
  String get adminRestartNow;

  /// No description provided for @adminRestartNowHint.
  ///
  /// In en, this message translates to:
  /// **'Offline for about a minute'**
  String get adminRestartNowHint;

  /// No description provided for @adminRestartConfirm.
  ///
  /// In en, this message translates to:
  /// **'Restart the camera?'**
  String get adminRestartConfirm;

  /// No description provided for @adminRestartAction.
  ///
  /// In en, this message translates to:
  /// **'Restart'**
  String get adminRestartAction;

  /// No description provided for @adminRestarting.
  ///
  /// In en, this message translates to:
  /// **'Restarting'**
  String get adminRestarting;

  /// No description provided for @adminScheduledRestart.
  ///
  /// In en, this message translates to:
  /// **'Scheduled restart'**
  String get adminScheduledRestart;

  /// No description provided for @adminFactoryReset.
  ///
  /// In en, this message translates to:
  /// **'Factory reset'**
  String get adminFactoryReset;

  /// No description provided for @adminFactoryResetHint.
  ///
  /// In en, this message translates to:
  /// **'Erases its settings, users and password'**
  String get adminFactoryResetHint;

  /// No description provided for @adminResetConfirm1.
  ///
  /// In en, this message translates to:
  /// **'Reset to factory settings?'**
  String get adminResetConfirm1;

  /// No description provided for @adminResetConfirm1Helper.
  ///
  /// In en, this message translates to:
  /// **'Everything on the camera is erased'**
  String get adminResetConfirm1Helper;

  /// No description provided for @adminResetContinue.
  ///
  /// In en, this message translates to:
  /// **'Continue'**
  String get adminResetContinue;

  /// No description provided for @adminResetConfirm2.
  ///
  /// In en, this message translates to:
  /// **'Remove it from the hub?'**
  String get adminResetConfirm2;

  /// Factory reset, second step, Phone only
  ///
  /// In en, this message translates to:
  /// **'Remove it from this phone?'**
  String get adminResetConfirm2Phone;

  /// No description provided for @adminResetConfirm2Helper.
  ///
  /// In en, this message translates to:
  /// **'Its clips and history go too'**
  String get adminResetConfirm2Helper;

  /// No description provided for @adminResetAction.
  ///
  /// In en, this message translates to:
  /// **'Reset'**
  String get adminResetAction;

  /// No description provided for @adminResetDone.
  ///
  /// In en, this message translates to:
  /// **'Camera reset'**
  String get adminResetDone;

  /// No description provided for @adminAddressType.
  ///
  /// In en, this message translates to:
  /// **'Address'**
  String get adminAddressType;

  /// No description provided for @adminDhcp.
  ///
  /// In en, this message translates to:
  /// **'From the router'**
  String get adminDhcp;

  /// No description provided for @adminStatic.
  ///
  /// In en, this message translates to:
  /// **'Fixed'**
  String get adminStatic;

  /// No description provided for @adminIpAddress.
  ///
  /// In en, this message translates to:
  /// **'IP address'**
  String get adminIpAddress;

  /// No description provided for @adminMask.
  ///
  /// In en, this message translates to:
  /// **'Mask'**
  String get adminMask;

  /// No description provided for @adminGateway.
  ///
  /// In en, this message translates to:
  /// **'Gateway'**
  String get adminGateway;

  /// No description provided for @adminAddressTitle.
  ///
  /// In en, this message translates to:
  /// **'Camera address'**
  String get adminAddressTitle;

  /// No description provided for @adminAddressProblem.
  ///
  /// In en, this message translates to:
  /// **'Check the address, mask and gateway'**
  String get adminAddressProblem;

  /// No description provided for @adminMoveConfirm.
  ///
  /// In en, this message translates to:
  /// **'Move the camera?'**
  String get adminMoveConfirm;

  /// No description provided for @adminMoveHelper.
  ///
  /// In en, this message translates to:
  /// **'Camstead follows it to the new address'**
  String get adminMoveHelper;

  /// No description provided for @adminMoveAction.
  ///
  /// In en, this message translates to:
  /// **'Move'**
  String get adminMoveAction;

  /// No description provided for @adminDnsAuto.
  ///
  /// In en, this message translates to:
  /// **'DNS from the router'**
  String get adminDnsAuto;

  /// No description provided for @adminDnsPrimary.
  ///
  /// In en, this message translates to:
  /// **'DNS server'**
  String get adminDnsPrimary;

  /// No description provided for @adminDnsSecondary.
  ///
  /// In en, this message translates to:
  /// **'Second DNS'**
  String get adminDnsSecondary;

  /// No description provided for @adminDnsProblem.
  ///
  /// In en, this message translates to:
  /// **'Not an IPv4 address'**
  String get adminDnsProblem;

  /// No description provided for @adminServices.
  ///
  /// In en, this message translates to:
  /// **'Services'**
  String get adminServices;

  /// No description provided for @adminPort.
  ///
  /// In en, this message translates to:
  /// **'Port {port}'**
  String adminPort(int port);

  /// No description provided for @adminPortTitle.
  ///
  /// In en, this message translates to:
  /// **'{service} port'**
  String adminPortTitle(String service);

  /// No description provided for @adminPortProblem.
  ///
  /// In en, this message translates to:
  /// **'1 to 65535, not used by another service'**
  String get adminPortProblem;

  /// No description provided for @adminNeeded.
  ///
  /// In en, this message translates to:
  /// **'Camstead needs it'**
  String get adminNeeded;

  /// No description provided for @adminAlwaysOn.
  ///
  /// In en, this message translates to:
  /// **'Always on'**
  String get adminAlwaysOn;

  /// No description provided for @adminRemoteAccess.
  ///
  /// In en, this message translates to:
  /// **'Outside access'**
  String get adminRemoteAccess;

  /// No description provided for @adminUpnp.
  ///
  /// In en, this message translates to:
  /// **'UPnP'**
  String get adminUpnp;

  /// No description provided for @adminUpnpHint.
  ///
  /// In en, this message translates to:
  /// **'Opens router ports. Turns off only'**
  String get adminUpnpHint;

  /// No description provided for @adminOn.
  ///
  /// In en, this message translates to:
  /// **'On'**
  String get adminOn;

  /// No description provided for @adminOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get adminOff;

  /// No description provided for @adminNetworkSaved.
  ///
  /// In en, this message translates to:
  /// **'Network saved'**
  String get adminNetworkSaved;

  /// No description provided for @adminFollowing.
  ///
  /// In en, this message translates to:
  /// **'Following the camera'**
  String get adminFollowing;

  /// No description provided for @adminMoved.
  ///
  /// In en, this message translates to:
  /// **'Now at {address}'**
  String adminMoved(String address);

  /// No description provided for @adminLost.
  ///
  /// In en, this message translates to:
  /// **'Camera not found'**
  String get adminLost;

  /// No description provided for @adminFindIt.
  ///
  /// In en, this message translates to:
  /// **'Find it'**
  String get adminFindIt;

  /// No description provided for @adminMac.
  ///
  /// In en, this message translates to:
  /// **'MAC {mac}'**
  String adminMac(String mac);

  /// No description provided for @adminNotHubNetwork.
  ///
  /// In en, this message translates to:
  /// **'The hub isn\'t on that network'**
  String get adminNotHubNetwork;

  /// Phone only: a fixed address on a network this phone is not on
  ///
  /// In en, this message translates to:
  /// **'This phone isn\'t on that network'**
  String get adminNotHubNetworkPhone;

  /// No description provided for @adminAddressInUse.
  ///
  /// In en, this message translates to:
  /// **'That address is taken'**
  String get adminAddressInUse;

  /// No description provided for @adminCantFollow.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t find it at that address'**
  String get adminCantFollow;

  /// Settings → Alerts (the row and the page), a camera's settings row, and the bell in live view: what this phone gets alerts about
  ///
  /// In en, this message translates to:
  /// **'Alerts'**
  String get alertsTitle;

  /// A camera's alerts page, its title
  ///
  /// In en, this message translates to:
  /// **'{camera} alerts'**
  String alertsCameraTitle(String camera);

  /// The home set to Home: a column on a camera's alerts page, a line on its card
  ///
  /// In en, this message translates to:
  /// **'Home'**
  String get alertsHome;

  /// The home set to Away: a column on a camera's alerts page, a line on its card
  ///
  /// In en, this message translates to:
  /// **'Away'**
  String get alertsAway;

  /// Badge on the column the home is set to at the moment
  ///
  /// In en, this message translates to:
  /// **'Now'**
  String get alertsNow;

  /// Over the kinds on a camera's alerts page; the two columns beside it are Home and Away
  ///
  /// In en, this message translates to:
  /// **'Alert me about'**
  String get alertsAbout;

  /// A kind of alert: someone rings the doorbell
  ///
  /// In en, this message translates to:
  /// **'Rings'**
  String get alertsKindRings;

  /// No description provided for @alertsKindCars.
  ///
  /// In en, this message translates to:
  /// **'Cars'**
  String get alertsKindCars;

  /// No description provided for @alertsKindSounds.
  ///
  /// In en, this message translates to:
  /// **'Loud sounds'**
  String get alertsKindSounds;

  /// A kind of alert: anything moving, where the camera doesn't say what
  ///
  /// In en, this message translates to:
  /// **'Any motion'**
  String get alertsKindMotion;

  /// On a camera's card beside Home or Away: no alerts then
  ///
  /// In en, this message translates to:
  /// **'No alerts'**
  String get alertsNothing;

  /// Settings → Alerts, the answer on top: which cameras would alert right now
  ///
  /// In en, this message translates to:
  /// **'Every camera alerts you'**
  String get alertsReadyAll;

  /// The same, one camera of several
  ///
  /// In en, this message translates to:
  /// **'Only {camera} alerts you'**
  String alertsReadyOnly(String camera);

  /// The same, the only camera there is
  ///
  /// In en, this message translates to:
  /// **'{camera} alerts you'**
  String alertsReadyOne(String camera);

  /// The same, several
  ///
  /// In en, this message translates to:
  /// **'{count} of {total} cameras alert you'**
  String alertsReadySome(int count, int total);

  /// No description provided for @alertsReadyNone.
  ///
  /// In en, this message translates to:
  /// **'No camera alerts you'**
  String get alertsReadyNone;

  /// Under the answer on top: the home is set to Home
  ///
  /// In en, this message translates to:
  /// **'Right now, in Home mode'**
  String get alertsReadyHome;

  /// Under the answer on top: the home is set to Away
  ///
  /// In en, this message translates to:
  /// **'Right now, in Away mode'**
  String get alertsReadyAway;

  /// Settings → Alerts, the answer on top during this phone's quiet hours
  ///
  /// In en, this message translates to:
  /// **'Quiet until {time}'**
  String alertsQuietNow(String time);

  /// Under Quiet until, with a doorbell
  ///
  /// In en, this message translates to:
  /// **'Rings come without a sound'**
  String get alertsQuietRings;

  /// No description provided for @alertsQuietNone.
  ///
  /// In en, this message translates to:
  /// **'No alerts until then'**
  String get alertsQuietNone;

  /// A camera's alerts page: hold its alerts for a while
  ///
  /// In en, this message translates to:
  /// **'Snooze'**
  String get alertsSnooze;

  /// Under Snooze on a doorbell
  ///
  /// In en, this message translates to:
  /// **'Rings still come'**
  String get alertsSnoozeRings;

  /// Under Snooze on a camera without a doorbell button
  ///
  /// In en, this message translates to:
  /// **'No alerts from this camera'**
  String get alertsSnoozeHelper;

  /// No description provided for @alertsSnoozeHalfHour.
  ///
  /// In en, this message translates to:
  /// **'30 min'**
  String get alertsSnoozeHalfHour;

  /// No description provided for @alertsSnoozeHour.
  ///
  /// In en, this message translates to:
  /// **'1 hour'**
  String get alertsSnoozeHour;

  /// No description provided for @alertsSnoozeFourHours.
  ///
  /// In en, this message translates to:
  /// **'4 hours'**
  String get alertsSnoozeFourHours;

  /// Snooze until the next 8:00
  ///
  /// In en, this message translates to:
  /// **'Until morning'**
  String get alertsSnoozeMorning;

  /// A camera's card and page while its alerts are held
  ///
  /// In en, this message translates to:
  /// **'Snoozed until {time}'**
  String alertsSnoozedUntil(String time);

  /// Button beside Snoozed until: alerts come again
  ///
  /// In en, this message translates to:
  /// **'End'**
  String get alertsSnoozeEnd;

  /// A camera's alerts page: the same ticks on every other camera
  ///
  /// In en, this message translates to:
  /// **'Use on all cameras'**
  String get alertsUseOnAll;

  /// No description provided for @alertsUseOnAllTitle.
  ///
  /// In en, this message translates to:
  /// **'Use on all cameras?'**
  String get alertsUseOnAllTitle;

  /// No description provided for @alertsUseOnAllHelper.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Replaces the ticks on 1 camera} other{Replaces the ticks on {count} cameras}}'**
  String alertsUseOnAllHelper(int count);

  /// No description provided for @alertsUseOnAllConfirm.
  ///
  /// In en, this message translates to:
  /// **'Use'**
  String get alertsUseOnAllConfirm;

  /// Toast after Use on all cameras
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Used on 1 camera} other{Used on {count} cameras}}'**
  String alertsUsedOnAll(int count);

  /// Under the ticks with a hub from before alerts per mode: at Home it alerts as in Away, or rings and crying only
  ///
  /// In en, this message translates to:
  /// **'Update your hub to pick each kind at Home'**
  String get alertsOldHub;

  /// Phone only (no hub): under the ticks and the cameras
  ///
  /// In en, this message translates to:
  /// **'Alerts come while the home is set to Away'**
  String get alertsPhoneOnly;

  /// No description provided for @alertsNoCameras.
  ///
  /// In en, this message translates to:
  /// **'Add a camera to get alerts'**
  String get alertsNoCameras;

  /// A camera that reports nothing: its alerts page is empty
  ///
  /// In en, this message translates to:
  /// **'This camera has no alerts'**
  String get alertsNothingToPick;

  /// Settings → Alerts, over quiet hours, pictures and the ring's sound
  ///
  /// In en, this message translates to:
  /// **'On this phone'**
  String get alertsThisPhone;

  /// No description provided for @alertsThisComputer.
  ///
  /// In en, this message translates to:
  /// **'On this computer'**
  String get alertsThisComputer;

  /// A picture of the event in each alert, encrypted end to end and kept by the hub's helper for an hour
  ///
  /// In en, this message translates to:
  /// **'Pictures in alerts'**
  String get alertsPictures;

  /// No description provided for @alertsPicturesHelper.
  ///
  /// In en, this message translates to:
  /// **'Private, gone after an hour'**
  String get alertsPicturesHelper;

  /// On an event's page and as a notification's button: opens that camera's alerts
  ///
  /// In en, this message translates to:
  /// **'Alert settings'**
  String get alertsOpen;

  /// A notification's button: holds that camera's alerts for an hour without opening the app
  ///
  /// In en, this message translates to:
  /// **'Snooze 1 hour'**
  String get alertsActionSnooze;

  /// A notification after Snooze 1 hour when the hub didn't answer. A tap opens that camera's alerts
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t snooze'**
  String get alertsActionFailed;

  /// No description provided for @alertsActionFailedHelper.
  ///
  /// In en, this message translates to:
  /// **'Tap to try in Camstead'**
  String get alertsActionFailedHelper;

  /// Under I'm home and I'm away on the cameras tab: the one camera that alerts this phone then
  ///
  /// In en, this message translates to:
  /// **'{name} only'**
  String alertsModeOnly(String name);

  /// Under I'm home and I'm away: how many cameras alert this phone then
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera} other{{count} cameras}}'**
  String alertsModeSome(int count);

  /// Under I'm home and I'm away: every camera alerts this phone then
  ///
  /// In en, this message translates to:
  /// **'All cameras'**
  String get alertsModeAll;

  /// No description provided for @automationsTitle.
  ///
  /// In en, this message translates to:
  /// **'Automations'**
  String get automationsTitle;

  /// No description provided for @automationsSettingsHint.
  ///
  /// In en, this message translates to:
  /// **'When this happens, do that'**
  String get automationsSettingsHint;

  /// No description provided for @automationsPhoneNote.
  ///
  /// In en, this message translates to:
  /// **'Runs only while Camstead is open'**
  String get automationsPhoneNote;

  /// No description provided for @automationsEmpty.
  ///
  /// In en, this message translates to:
  /// **'No automations yet'**
  String get automationsEmpty;

  /// No description provided for @automationsEmptyHelper.
  ///
  /// In en, this message translates to:
  /// **'Lights, alerts and more, on their own'**
  String get automationsEmptyHelper;

  /// No description provided for @automationsAdd.
  ///
  /// In en, this message translates to:
  /// **'Add'**
  String get automationsAdd;

  /// No description provided for @automationsTemplatesTitle.
  ///
  /// In en, this message translates to:
  /// **'Start from'**
  String get automationsTemplatesTitle;

  /// No description provided for @automationsTemplatePersonNight.
  ///
  /// In en, this message translates to:
  /// **'Person at night'**
  String get automationsTemplatePersonNight;

  /// No description provided for @automationsTemplatePersonNightHint.
  ///
  /// In en, this message translates to:
  /// **'Light on and an alert'**
  String get automationsTemplatePersonNightHint;

  /// No description provided for @automationsTemplateLeft.
  ///
  /// In en, this message translates to:
  /// **'Everyone left'**
  String get automationsTemplateLeft;

  /// No description provided for @automationsTemplateLeftHint.
  ///
  /// In en, this message translates to:
  /// **'Privacy off on every camera'**
  String get automationsTemplateLeftHint;

  /// No description provided for @automationsTemplateHome.
  ///
  /// In en, this message translates to:
  /// **'Someone home'**
  String get automationsTemplateHome;

  /// No description provided for @automationsTemplateHomeHint.
  ///
  /// In en, this message translates to:
  /// **'Every camera goes private'**
  String get automationsTemplateHomeHint;

  /// No description provided for @automationsTemplateDoorbell.
  ///
  /// In en, this message translates to:
  /// **'Doorbell'**
  String get automationsTemplateDoorbell;

  /// No description provided for @automationsTemplateDoorbellHint.
  ///
  /// In en, this message translates to:
  /// **'Record a clip and alert'**
  String get automationsTemplateDoorbellHint;

  /// No description provided for @automationsTemplateBlank.
  ///
  /// In en, this message translates to:
  /// **'Blank'**
  String get automationsTemplateBlank;

  /// No description provided for @automationsTemplateBlankHint.
  ///
  /// In en, this message translates to:
  /// **'Build it step by step'**
  String get automationsTemplateBlankHint;

  /// No description provided for @automationsRanAt.
  ///
  /// In en, this message translates to:
  /// **'Ran {time}'**
  String automationsRanAt(String time);

  /// No description provided for @automationsFailedAt.
  ///
  /// In en, this message translates to:
  /// **'Failed {time}'**
  String automationsFailedAt(String time);

  /// No description provided for @automationsNeverRan.
  ///
  /// In en, this message translates to:
  /// **'Never ran'**
  String get automationsNeverRan;

  /// No description provided for @automationsAnyCamera.
  ///
  /// In en, this message translates to:
  /// **'Any camera'**
  String get automationsAnyCamera;

  /// No description provided for @automationsWhenAway.
  ///
  /// In en, this message translates to:
  /// **'Everyone left'**
  String get automationsWhenAway;

  /// No description provided for @automationsWhenHome.
  ///
  /// In en, this message translates to:
  /// **'Someone home'**
  String get automationsWhenHome;

  /// No description provided for @automationsDoorbell.
  ///
  /// In en, this message translates to:
  /// **'Doorbell'**
  String get automationsDoorbell;

  /// No description provided for @automationsNewTitle.
  ///
  /// In en, this message translates to:
  /// **'New automation'**
  String get automationsNewTitle;

  /// No description provided for @automationsEditTitle.
  ///
  /// In en, this message translates to:
  /// **'Edit automation'**
  String get automationsEditTitle;

  /// No description provided for @automationsName.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get automationsName;

  /// No description provided for @automationsWhen.
  ///
  /// In en, this message translates to:
  /// **'When'**
  String get automationsWhen;

  /// No description provided for @automationsIf.
  ///
  /// In en, this message translates to:
  /// **'If'**
  String get automationsIf;

  /// No description provided for @automationsThen.
  ///
  /// In en, this message translates to:
  /// **'Then'**
  String get automationsThen;

  /// No description provided for @automationsTriggerDetection.
  ///
  /// In en, this message translates to:
  /// **'Detection'**
  String get automationsTriggerDetection;

  /// No description provided for @automationsTriggerMode.
  ///
  /// In en, this message translates to:
  /// **'Home or Away'**
  String get automationsTriggerMode;

  /// No description provided for @automationsAnyMode.
  ///
  /// In en, this message translates to:
  /// **'Any mode'**
  String get automationsAnyMode;

  /// No description provided for @automationsOnlyHours.
  ///
  /// In en, this message translates to:
  /// **'Only at set hours'**
  String get automationsOnlyHours;

  /// No description provided for @automationsOnlyHoursHint.
  ///
  /// In en, this message translates to:
  /// **'In this device\'s time zone'**
  String get automationsOnlyHoursHint;

  /// No description provided for @automationsCooldown.
  ///
  /// In en, this message translates to:
  /// **'Rest between runs'**
  String get automationsCooldown;

  /// No description provided for @automationsCooldownHint.
  ///
  /// In en, this message translates to:
  /// **'It won\'t run again sooner'**
  String get automationsCooldownHint;

  /// No description provided for @automationsAddStep.
  ///
  /// In en, this message translates to:
  /// **'Add step'**
  String get automationsAddStep;

  /// No description provided for @automationsStepsTitle.
  ///
  /// In en, this message translates to:
  /// **'Add a step'**
  String get automationsStepsTitle;

  /// No description provided for @automationsActionPush.
  ///
  /// In en, this message translates to:
  /// **'Alert'**
  String get automationsActionPush;

  /// No description provided for @automationsActionPushHint.
  ///
  /// In en, this message translates to:
  /// **'Follows each device\'s alert settings'**
  String get automationsActionPushHint;

  /// No description provided for @automationsActionEmail.
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get automationsActionEmail;

  /// No description provided for @automationsActionEmailHint.
  ///
  /// In en, this message translates to:
  /// **'The hub\'s mail, with the picture'**
  String get automationsActionEmailHint;

  /// No description provided for @automationsActionEmailOff.
  ///
  /// In en, this message translates to:
  /// **'Set up Settings → Email first'**
  String get automationsActionEmailOff;

  /// No description provided for @automationsActionRecord.
  ///
  /// In en, this message translates to:
  /// **'Record clip'**
  String get automationsActionRecord;

  /// No description provided for @automationsActionRecordHint.
  ///
  /// In en, this message translates to:
  /// **'From a few seconds before'**
  String get automationsActionRecordHint;

  /// No description provided for @automationsActionLight.
  ///
  /// In en, this message translates to:
  /// **'Light on'**
  String get automationsActionLight;

  /// No description provided for @automationsActionLightHint.
  ///
  /// In en, this message translates to:
  /// **'Then off again'**
  String get automationsActionLightHint;

  /// No description provided for @automationsActionPreset.
  ///
  /// In en, this message translates to:
  /// **'Go to preset'**
  String get automationsActionPreset;

  /// No description provided for @automationsActionPresetHint.
  ///
  /// In en, this message translates to:
  /// **'Turn the camera'**
  String get automationsActionPresetHint;

  /// No description provided for @automationsActionPrivacyOn.
  ///
  /// In en, this message translates to:
  /// **'Privacy on'**
  String get automationsActionPrivacyOn;

  /// No description provided for @automationsActionPrivacyOff.
  ///
  /// In en, this message translates to:
  /// **'Privacy off'**
  String get automationsActionPrivacyOff;

  /// No description provided for @automationsActionPrivacyHint.
  ///
  /// In en, this message translates to:
  /// **'Hide or wake cameras'**
  String get automationsActionPrivacyHint;

  /// No description provided for @automationsActionPrivacyOnHint.
  ///
  /// In en, this message translates to:
  /// **'No video or events'**
  String get automationsActionPrivacyOnHint;

  /// No description provided for @automationsActionPrivacyOffHint.
  ///
  /// In en, this message translates to:
  /// **'Cameras watch again'**
  String get automationsActionPrivacyOffHint;

  /// No description provided for @automationsActionMode.
  ///
  /// In en, this message translates to:
  /// **'Switch mode'**
  String get automationsActionMode;

  /// No description provided for @automationsActionModeHint.
  ///
  /// In en, this message translates to:
  /// **'Home or Away'**
  String get automationsActionModeHint;

  /// No description provided for @automationsActionWebhook.
  ///
  /// In en, this message translates to:
  /// **'Webhook'**
  String get automationsActionWebhook;

  /// No description provided for @automationsActionWebhookHint.
  ///
  /// In en, this message translates to:
  /// **'Post to an address'**
  String get automationsActionWebhookHint;

  /// No description provided for @automationsActionMqtt.
  ///
  /// In en, this message translates to:
  /// **'MQTT'**
  String get automationsActionMqtt;

  /// No description provided for @automationsActionMqttHint.
  ///
  /// In en, this message translates to:
  /// **'Publish on the MQTT bridge'**
  String get automationsActionMqttHint;

  /// No description provided for @automationsActionMqttOff.
  ///
  /// In en, this message translates to:
  /// **'The hub has no MQTT bridge'**
  String get automationsActionMqttOff;

  /// No description provided for @automationsActionSiren.
  ///
  /// In en, this message translates to:
  /// **'Siren'**
  String get automationsActionSiren;

  /// No description provided for @automationsActionSirenHint.
  ///
  /// In en, this message translates to:
  /// **'Loud. Tests never sound it'**
  String get automationsActionSirenHint;

  /// No description provided for @automationsLoud.
  ///
  /// In en, this message translates to:
  /// **'Loud'**
  String get automationsLoud;

  /// No description provided for @automationsActionOther.
  ///
  /// In en, this message translates to:
  /// **'Other step'**
  String get automationsActionOther;

  /// No description provided for @automationsCameraTrigger.
  ///
  /// In en, this message translates to:
  /// **'The camera that saw it'**
  String get automationsCameraTrigger;

  /// No description provided for @automationsCameraAll.
  ///
  /// In en, this message translates to:
  /// **'Every camera'**
  String get automationsCameraAll;

  /// No description provided for @automationsCamera.
  ///
  /// In en, this message translates to:
  /// **'Camera'**
  String get automationsCamera;

  /// No description provided for @automationsFor.
  ///
  /// In en, this message translates to:
  /// **'For'**
  String get automationsFor;

  /// No description provided for @automationsDelay.
  ///
  /// In en, this message translates to:
  /// **'Wait first'**
  String get automationsDelay;

  /// No description provided for @automationsNoDelay.
  ///
  /// In en, this message translates to:
  /// **'At once'**
  String get automationsNoDelay;

  /// No description provided for @automationsAfter.
  ///
  /// In en, this message translates to:
  /// **'After {time}'**
  String automationsAfter(String time);

  /// No description provided for @automationsSeconds.
  ///
  /// In en, this message translates to:
  /// **'{count} s'**
  String automationsSeconds(int count);

  /// No description provided for @automationsMinutes.
  ///
  /// In en, this message translates to:
  /// **'{count} min'**
  String automationsMinutes(int count);

  /// No description provided for @automationsPreset.
  ///
  /// In en, this message translates to:
  /// **'Preset'**
  String get automationsPreset;

  /// No description provided for @automationsPresetNumber.
  ///
  /// In en, this message translates to:
  /// **'Preset {number}'**
  String automationsPresetNumber(int number);

  /// No description provided for @automationsWebhookUrl.
  ///
  /// In en, this message translates to:
  /// **'Address'**
  String get automationsWebhookUrl;

  /// No description provided for @automationsWebhookHeader.
  ///
  /// In en, this message translates to:
  /// **'Header'**
  String get automationsWebhookHeader;

  /// No description provided for @automationsWebhookSecret.
  ///
  /// In en, this message translates to:
  /// **'Secret'**
  String get automationsWebhookSecret;

  /// No description provided for @automationsWebhookSecretSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get automationsWebhookSecretSaved;

  /// No description provided for @automationsWebhookSecretNone.
  ///
  /// In en, this message translates to:
  /// **'None'**
  String get automationsWebhookSecretNone;

  /// No description provided for @automationsWebhookSecretHint.
  ///
  /// In en, this message translates to:
  /// **'Sent in the header, never shown'**
  String get automationsWebhookSecretHint;

  /// No description provided for @automationsDone.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get automationsDone;

  /// No description provided for @automationsRemoveStep.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get automationsRemoveStep;

  /// No description provided for @automationsSave.
  ///
  /// In en, this message translates to:
  /// **'Save'**
  String get automationsSave;

  /// No description provided for @automationsTest.
  ///
  /// In en, this message translates to:
  /// **'Test'**
  String get automationsTest;

  /// No description provided for @automationsDelete.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get automationsDelete;

  /// No description provided for @automationsDeleteConfirm.
  ///
  /// In en, this message translates to:
  /// **'Delete automation?'**
  String get automationsDeleteConfirm;

  /// No description provided for @automationsDeleteHelper.
  ///
  /// In en, this message translates to:
  /// **'It stops at once'**
  String get automationsDeleteHelper;

  /// No description provided for @automationsSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get automationsSaved;

  /// No description provided for @automationsTestTitle.
  ///
  /// In en, this message translates to:
  /// **'Test results'**
  String get automationsTestTitle;

  /// No description provided for @automationsOutcomeOk.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get automationsOutcomeOk;

  /// No description provided for @automationsOutcomeSkipped.
  ///
  /// In en, this message translates to:
  /// **'Skipped'**
  String get automationsOutcomeSkipped;

  /// No description provided for @automationsOutcomeFailed.
  ///
  /// In en, this message translates to:
  /// **'Failed'**
  String get automationsOutcomeFailed;

  /// No description provided for @automationsReasonCameraOffline.
  ///
  /// In en, this message translates to:
  /// **'Camera offline'**
  String get automationsReasonCameraOffline;

  /// No description provided for @automationsReasonUnsupported.
  ///
  /// In en, this message translates to:
  /// **'The camera can\'t'**
  String get automationsReasonUnsupported;

  /// No description provided for @automationsReasonPrivacy.
  ///
  /// In en, this message translates to:
  /// **'Privacy mode is on'**
  String get automationsReasonPrivacy;

  /// No description provided for @automationsReasonNotSetUp.
  ///
  /// In en, this message translates to:
  /// **'Email isn\'t set up'**
  String get automationsReasonNotSetUp;

  /// No description provided for @automationsReasonMqttOff.
  ///
  /// In en, this message translates to:
  /// **'MQTT is off'**
  String get automationsReasonMqttOff;

  /// No description provided for @automationsReasonNeedsHub.
  ///
  /// In en, this message translates to:
  /// **'Needs a hub at home'**
  String get automationsReasonNeedsHub;

  /// No description provided for @automationsReasonAlreadySent.
  ///
  /// In en, this message translates to:
  /// **'Alerted already'**
  String get automationsReasonAlreadySent;

  /// No description provided for @automationsReasonTest.
  ///
  /// In en, this message translates to:
  /// **'Never in a test'**
  String get automationsReasonTest;

  /// No description provided for @automationsReasonNobody.
  ///
  /// In en, this message translates to:
  /// **'No device took it'**
  String get automationsReasonNobody;

  /// No description provided for @automationsReasonRate.
  ///
  /// In en, this message translates to:
  /// **'Too many at once'**
  String get automationsReasonRate;

  /// No description provided for @automationsReasonRefused.
  ///
  /// In en, this message translates to:
  /// **'The server refused'**
  String get automationsReasonRefused;

  /// No description provided for @automationsReasonTimeout.
  ///
  /// In en, this message translates to:
  /// **'No answer'**
  String get automationsReasonTimeout;

  /// No description provided for @automationsReasonDiskFull.
  ///
  /// In en, this message translates to:
  /// **'The disk is full'**
  String get automationsReasonDiskFull;

  /// No description provided for @automationsReasonUnchanged.
  ///
  /// In en, this message translates to:
  /// **'Nothing to change'**
  String get automationsReasonUnchanged;

  /// No description provided for @automationsReasonFailed.
  ///
  /// In en, this message translates to:
  /// **'Didn\'t work'**
  String get automationsReasonFailed;

  /// No description provided for @automationsNeedName.
  ///
  /// In en, this message translates to:
  /// **'Give it a name'**
  String get automationsNeedName;

  /// No description provided for @automationsNeedStep.
  ///
  /// In en, this message translates to:
  /// **'Add a step'**
  String get automationsNeedStep;

  /// No description provided for @automationsNeedDetection.
  ///
  /// In en, this message translates to:
  /// **'Pick a detection'**
  String get automationsNeedDetection;

  /// No description provided for @automationsNoticeTitle.
  ///
  /// In en, this message translates to:
  /// **'Automation'**
  String get automationsNoticeTitle;

  /// No description provided for @automationsActivityChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed {name}'**
  String automationsActivityChanged(String name);

  /// No description provided for @automationsActivityRan.
  ///
  /// In en, this message translates to:
  /// **'Ran {name}'**
  String automationsActivityRan(String name);

  /// No description provided for @automationsActivityFailed.
  ///
  /// In en, this message translates to:
  /// **'{name} failed'**
  String automationsActivityFailed(String name);

  /// Add camera → Other camera: the searchable list of camera brands the hub has presets for (ADR 0052)
  ///
  /// In en, this message translates to:
  /// **'Which brand?'**
  String get brandPresetsTitle;

  /// Under brandPresetsTitle: a brand not in the list can still be added by its RTSP link
  ///
  /// In en, this message translates to:
  /// **'Or paste its video link'**
  String get brandPresetsHelper;

  /// Hint in the brand list's search field
  ///
  /// In en, this message translates to:
  /// **'Search brands'**
  String get brandPresetsSearch;

  /// The brand search found nothing
  ///
  /// In en, this message translates to:
  /// **'No brand by that name'**
  String get brandPresetsNone;

  /// The hub couldn't list brands (an older hub without the catalog): Paste link still works
  ///
  /// In en, this message translates to:
  /// **'Brands need a newer hub'**
  String get brandPresetsUnavailable;

  /// Reading the brand list failed (the hub didn't answer); Retry is next to it
  ///
  /// In en, this message translates to:
  /// **'Brands didn\'t load'**
  String get brandPresetsFailed;

  /// Brand search row for "onvif": a camera of any brand that speaks ONVIF, added by its address
  ///
  /// In en, this message translates to:
  /// **'ONVIF camera'**
  String get brandPresetsGenericOnvif;

  /// No description provided for @brandPresetsGenericOnvifLine.
  ///
  /// In en, this message translates to:
  /// **'Any brand, by its address'**
  String get brandPresetsGenericOnvifLine;

  /// Brand search row for "rtsp": any camera with an RTSP link (opens Paste link)
  ///
  /// In en, this message translates to:
  /// **'RTSP camera'**
  String get brandPresetsGenericRtsp;

  /// No description provided for @brandPresetsGenericRtspLine.
  ///
  /// In en, this message translates to:
  /// **'Any brand, by its video link'**
  String get brandPresetsGenericRtspLine;

  /// Button on the brand list: add any camera by its RTSP link (the old Other camera form)
  ///
  /// In en, this message translates to:
  /// **'Paste link'**
  String get brandPresetsPaste;

  /// Under the Other camera button on Add camera (ADR 0052)
  ///
  /// In en, this message translates to:
  /// **'Pick its brand, or paste a link'**
  String get brandPresetsOtherHelper;

  /// A brand with several product lines: choose the camera, the recorder or the doorbell line
  ///
  /// In en, this message translates to:
  /// **'Which kind?'**
  String get brandPresetsLineTitle;

  /// Add camera, Other camera: header of the brands most owners pick, above the A to Z list
  ///
  /// In en, this message translates to:
  /// **'Popular'**
  String get brandPresetsPopular;

  /// Add camera, Other camera: header of the rest of the brands, in alphabetical order, under Popular
  ///
  /// In en, this message translates to:
  /// **'A to Z'**
  String get brandPresetsAllBrands;

  /// Title of the sheet a brand opens before its form: what to switch on in the camera's own app or page first. The brand's name sits under it
  ///
  /// In en, this message translates to:
  /// **'Get it ready'**
  String get brandPresetsReadyTitle;

  /// Button on the Get it ready sheet: opens the maker's own help page in the browser. Two words at most
  ///
  /// In en, this message translates to:
  /// **'Open guide'**
  String get brandPresetsReadyGuide;

  /// Button on the Get it ready sheet: the owner did the steps, go on to the brand's form
  ///
  /// In en, this message translates to:
  /// **'It\'s ready'**
  String get brandPresetsReadyDone;

  /// Button on Reolink's Get it ready sheet, where Camstead does the setup and there is nothing to get ready first
  ///
  /// In en, this message translates to:
  /// **'Continue'**
  String get brandPresetsReadyContinue;

  /// Spoken label of a numbered line on the Get it ready sheet (the number itself is shown as a digit)
  ///
  /// In en, this message translates to:
  /// **'Step {number}'**
  String brandPresetsReadyStep(int number);

  /// Toast when the maker's help page doesn't open (no browser, or the phone refused)
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t open the page'**
  String get brandPresetsGuideFailed;

  /// Header of the brand's one or two setup lines (what to switch on in the maker's app or on the camera first)
  ///
  /// In en, this message translates to:
  /// **'Before you start'**
  String get brandPresetsFirst;

  /// The camera's (or recorder's) IP address on the brand's form; a port may follow it
  ///
  /// In en, this message translates to:
  /// **'Address'**
  String get brandPresetsAddress;

  /// The typed camera address isn't one
  ///
  /// In en, this message translates to:
  /// **'An address like 192.168.1.50'**
  String get brandPresetsAddressInvalid;

  /// A recorder's camera, by its number on the recorder
  ///
  /// In en, this message translates to:
  /// **'Channel'**
  String get brandPresetsChannel;

  /// Under the channel field: the recorder's channel numbers
  ///
  /// In en, this message translates to:
  /// **'From {first} to {max}'**
  String brandPresetsChannelHelper(int first, int max);

  /// The channel typed is outside the recorder's range
  ///
  /// In en, this message translates to:
  /// **'Not a channel it has'**
  String get brandPresetsChannelInvalid;

  /// Under the password on a brand whose cameras lock the hub out after wrong logins (Hikvision: 5 tries, 30 minutes)
  ///
  /// In en, this message translates to:
  /// **'{tries} wrong tries lock it for {minutes} min'**
  String brandPresetsLockout(int tries, int minutes);

  /// A brand whose app shows the camera's link (UniFi Protect, eufy): the field to paste it in
  ///
  /// In en, this message translates to:
  /// **'Its video link'**
  String get brandPresetsLink;

  /// A pasted link had a user and password in it: they went to the user and password fields, and the link no longer has them
  ///
  /// In en, this message translates to:
  /// **'Login moved to its own fields'**
  String get brandPresetsLoginMoved;

  /// UniFi Protect (ADR 0056): the address of the UniFi console (UDM, UCG, UNVR, Cloud Key) whose cameras are added, instead of a camera's
  ///
  /// In en, this message translates to:
  /// **'Console address'**
  String get brandPresetsConsole;

  /// UniFi Protect: the field for the API key the owner makes on the console (Settings, Control Plane, Integrations); it replaces the user name and password
  ///
  /// In en, this message translates to:
  /// **'API key'**
  String get brandPresetsApiKey;

  /// Under the API key field: it was left empty
  ///
  /// In en, this message translates to:
  /// **'Paste the key from UniFi'**
  String get brandPresetsApiKeyMissing;

  /// Under the API key field: the console answered that the key is wrong or revoked (the hub doesn't try it again for 30 minutes)
  ///
  /// In en, this message translates to:
  /// **'The console refused this key'**
  String get brandPresetsApiKeyRefused;

  /// Tapo (ADR 0059): the field for the owner's TP-Link ID password, which the camera checks itself on the home network; beside the Camera Account's user and password, or alone for battery cameras and hubs. Also the helper on a Tapo camera's line where a lost or changed password is given again
  ///
  /// In en, this message translates to:
  /// **'TP-Link password'**
  String get brandPresetsCloudPassword;

  /// Under the TP-Link password field: which password it is, and that only the camera checks it, on the home network (nothing goes to TP-Link)
  ///
  /// In en, this message translates to:
  /// **'TP-Link ID password, the camera checks it at home'**
  String get brandPresetsCloudPasswordHelper;

  /// Under the TP-Link password field of a battery camera or hub: it was left empty
  ///
  /// In en, this message translates to:
  /// **'Enter your TP-Link password'**
  String get brandPresetsCloudPasswordMissing;

  /// Under the TP-Link password field: the camera or hub answered that the password is wrong (the hub doesn't try it again for 30 minutes)
  ///
  /// In en, this message translates to:
  /// **'The camera refused this password'**
  String get brandPresetsCloudPasswordRefused;

  /// Adding with a brand preset: the camera answered but has no stream at the brand's paths (RTSP off, another model). Its setup line says what to check
  ///
  /// In en, this message translates to:
  /// **'No video at its address'**
  String get brandPresetsNoStream;

  /// Add camera, a server that already holds cameras (ADR 0074: Home Assistant, Synology Surveillance Station, Frigate, Blue Iris): the field for its address (a port may follow it), instead of a camera's
  ///
  /// In en, this message translates to:
  /// **'Server address'**
  String get bridgesServer;

  /// Home Assistant (ADR 0075): the field for the long-lived access token the owner makes in Home Assistant (their profile, Security); it replaces the user name and password
  ///
  /// In en, this message translates to:
  /// **'Access token'**
  String get bridgesToken;

  /// Under the access token field: it was left empty
  ///
  /// In en, this message translates to:
  /// **'Paste a token'**
  String get bridgesTokenMissing;

  /// Under the access token field: Home Assistant answered that the token is wrong or revoked (the hub doesn't try it again for 30 minutes)
  ///
  /// In en, this message translates to:
  /// **'Token refused'**
  String get bridgesTokenRefused;

  /// Synology, Frigate, Blue Iris (ADR 0076 to 0078): the user name field, which is a user of that server (a DSM account, a Frigate or Blue Iris user), not a camera's
  ///
  /// In en, this message translates to:
  /// **'Server user'**
  String get bridgesServerUser;

  /// TP-Link Kasa (ADR 0079): the user name field, which is the TP-Link account's email; the camera checks it with the password on the home network
  ///
  /// In en, this message translates to:
  /// **'TP-Link email'**
  String get bridgesTpLinkEmail;

  /// DoorBird (ADR 0080): the user name field, a user made in the DoorBird app (like abcdef0001)
  ///
  /// In en, this message translates to:
  /// **'DoorBird user'**
  String get bridgesDoorbirdUser;

  /// An RTSPS camera shows another TLS certificate than the one the hub trusted when it was added (ADR 0055): its picture's state, and the toast for the hub error certificate_changed (live view waits)
  ///
  /// In en, this message translates to:
  /// **'Certificate changed'**
  String get cameraCertificateChanged;

  /// On the cameras, for the owner: this many RTSPS cameras show a new TLS certificate, so their video stops until the owner trusts it
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Certificate changed} other{Certificates changed}}'**
  String cameraCertificateBanner(int count);

  /// Under cameraCertificateBanner: a tap asks whether to trust the camera's new certificate
  ///
  /// In en, this message translates to:
  /// **'Tap to check the new one'**
  String get cameraCertificateBannerHelper;

  /// Asks the owner to trust an RTSPS camera's new TLS certificate (it changes when the camera is reset, or when another device answers at its address)
  ///
  /// In en, this message translates to:
  /// **'Camera changed. Trust it?'**
  String get cameraCertificateTrustTitle;

  /// Under cameraCertificateTrustTitle: the camera's name, and when trusting is right (otherwise something else may answer at its address)
  ///
  /// In en, this message translates to:
  /// **'{camera}: only if you reset or replaced it'**
  String cameraCertificateTrustHelper(String camera);

  /// Button: trust the camera's new certificate
  ///
  /// In en, this message translates to:
  /// **'Trust'**
  String get cameraCertificateTrust;

  /// Toast after the owner trusted an RTSPS camera's new certificate; its video comes back
  ///
  /// In en, this message translates to:
  /// **'Certificate trusted'**
  String get cameraCertificateTrusted;

  /// No description provided for @cameraPasswordsNeeded.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Password needed} other{Passwords needed}}'**
  String cameraPasswordsNeeded(num count);

  /// No description provided for @cameraPasswordsNeededHelper.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Tap to enter it again} other{Tap to enter them again}}'**
  String cameraPasswordsNeededHelper(num count);

  /// No description provided for @cameraPasswordsTitle.
  ///
  /// In en, this message translates to:
  /// **'Camera passwords'**
  String get cameraPasswordsTitle;

  /// No description provided for @cameraPasswordsHelper.
  ///
  /// In en, this message translates to:
  /// **'Each camera\'s own password'**
  String get cameraPasswordsHelper;

  /// No description provided for @cameraPasswordsSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get cameraPasswordsSaved;

  /// No description provided for @cameraRulesTitle.
  ///
  /// In en, this message translates to:
  /// **'Camera\'s own rules'**
  String get cameraRulesTitle;

  /// No description provided for @cameraRulesHint.
  ///
  /// In en, this message translates to:
  /// **'Made in its maker\'s app'**
  String get cameraRulesHint;

  /// No description provided for @cameraRulesNotice.
  ///
  /// In en, this message translates to:
  /// **'Switch them here. Edit them in the camera\'s app'**
  String get cameraRulesNotice;

  /// No description provided for @cameraRulesReadOnly.
  ///
  /// In en, this message translates to:
  /// **'Only the owner switches them'**
  String get cameraRulesReadOnly;

  /// No description provided for @cameraRulesEmpty.
  ///
  /// In en, this message translates to:
  /// **'No rules on this camera'**
  String get cameraRulesEmpty;

  /// No description provided for @cameraRulesEmptyHelper.
  ///
  /// In en, this message translates to:
  /// **'Make them in its maker\'s app'**
  String get cameraRulesEmptyHelper;

  /// No description provided for @cameraRulesOn.
  ///
  /// In en, this message translates to:
  /// **'Rule on'**
  String get cameraRulesOn;

  /// No description provided for @cameraRulesOff.
  ///
  /// In en, this message translates to:
  /// **'Rule off'**
  String get cameraRulesOff;

  /// No description provided for @cameraRulesSaving.
  ///
  /// In en, this message translates to:
  /// **'Saving…'**
  String get cameraRulesSaving;

  /// Camera settings → Network → Wi-Fi: the camera's Wi-Fi network, signal and a switch (ADR 0045)
  ///
  /// In en, this message translates to:
  /// **'Wi-Fi'**
  String get cameraWifiTitle;

  /// No description provided for @cameraWifiHint.
  ///
  /// In en, this message translates to:
  /// **'Network and signal'**
  String get cameraWifiHint;

  /// No description provided for @cameraWifiNetwork.
  ///
  /// In en, this message translates to:
  /// **'Network'**
  String get cameraWifiNetwork;

  /// No description provided for @cameraWifiSignal.
  ///
  /// In en, this message translates to:
  /// **'Signal'**
  String get cameraWifiSignal;

  /// No description provided for @cameraWifiBars4.
  ///
  /// In en, this message translates to:
  /// **'Excellent'**
  String get cameraWifiBars4;

  /// No description provided for @cameraWifiBars3.
  ///
  /// In en, this message translates to:
  /// **'Good'**
  String get cameraWifiBars3;

  /// No description provided for @cameraWifiBars2.
  ///
  /// In en, this message translates to:
  /// **'Fair'**
  String get cameraWifiBars2;

  /// No description provided for @cameraWifiBars1.
  ///
  /// In en, this message translates to:
  /// **'Weak'**
  String get cameraWifiBars1;

  /// No description provided for @cameraWifiBars0.
  ///
  /// In en, this message translates to:
  /// **'No signal'**
  String get cameraWifiBars0;

  /// Screen reader label of the signal bars
  ///
  /// In en, this message translates to:
  /// **'{bars} of 4 bars'**
  String cameraWifiBarsLabel(int bars);

  /// No description provided for @cameraWifiDbm.
  ///
  /// In en, this message translates to:
  /// **'{dbm} dBm'**
  String cameraWifiDbm(int dbm);

  /// No description provided for @cameraWifiBand.
  ///
  /// In en, this message translates to:
  /// **'Band'**
  String get cameraWifiBand;

  /// No description provided for @cameraWifiBand24.
  ///
  /// In en, this message translates to:
  /// **'2.4 GHz'**
  String get cameraWifiBand24;

  /// No description provided for @cameraWifiBand5.
  ///
  /// In en, this message translates to:
  /// **'5 GHz'**
  String get cameraWifiBand5;

  /// No description provided for @cameraWifiLink.
  ///
  /// In en, this message translates to:
  /// **'Connected by'**
  String get cameraWifiLink;

  /// No description provided for @cameraWifiLinkWifi.
  ///
  /// In en, this message translates to:
  /// **'Wi-Fi'**
  String get cameraWifiLinkWifi;

  /// No description provided for @cameraWifiLinkCable.
  ///
  /// In en, this message translates to:
  /// **'Cable'**
  String get cameraWifiLinkCable;

  /// No description provided for @cameraWifiCableNote.
  ///
  /// In en, this message translates to:
  /// **'It uses its cable while plugged in'**
  String get cameraWifiCableNote;

  /// No description provided for @cameraWifiChange.
  ///
  /// In en, this message translates to:
  /// **'Change network'**
  String get cameraWifiChange;

  /// No description provided for @cameraWifiPickTitle.
  ///
  /// In en, this message translates to:
  /// **'Choose a network'**
  String get cameraWifiPickTitle;

  /// No description provided for @cameraWifiScanning.
  ///
  /// In en, this message translates to:
  /// **'Looking for networks'**
  String get cameraWifiScanning;

  /// No description provided for @cameraWifiScanFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t list networks'**
  String get cameraWifiScanFailed;

  /// No description provided for @cameraWifiOther.
  ///
  /// In en, this message translates to:
  /// **'Other network'**
  String get cameraWifiOther;

  /// No description provided for @cameraWifiOtherHint.
  ///
  /// In en, this message translates to:
  /// **'Type its name'**
  String get cameraWifiOtherHint;

  /// No description provided for @cameraWifiOpen.
  ///
  /// In en, this message translates to:
  /// **'Open'**
  String get cameraWifiOpen;

  /// No description provided for @cameraWifiCurrent.
  ///
  /// In en, this message translates to:
  /// **'In use'**
  String get cameraWifiCurrent;

  /// No description provided for @cameraWifiPickFootnote.
  ///
  /// In en, this message translates to:
  /// **'Pick a network your hub is on'**
  String get cameraWifiPickFootnote;

  /// Phone only: the hub is this phone, which must reach the camera on its new network
  ///
  /// In en, this message translates to:
  /// **'Pick a network this phone is on'**
  String get cameraWifiPickFootnotePhone;

  /// No description provided for @cameraWifiJoinTitle.
  ///
  /// In en, this message translates to:
  /// **'Join a network'**
  String get cameraWifiJoinTitle;

  /// No description provided for @cameraWifiName.
  ///
  /// In en, this message translates to:
  /// **'Network name'**
  String get cameraWifiName;

  /// No description provided for @cameraWifiPassword.
  ///
  /// In en, this message translates to:
  /// **'Password'**
  String get cameraWifiPassword;

  /// No description provided for @cameraWifiPasswordOpen.
  ///
  /// In en, this message translates to:
  /// **'Empty if it\'s open'**
  String get cameraWifiPasswordOpen;

  /// No description provided for @cameraWifiShowPassword.
  ///
  /// In en, this message translates to:
  /// **'Show password'**
  String get cameraWifiShowPassword;

  /// No description provided for @cameraWifiHidePassword.
  ///
  /// In en, this message translates to:
  /// **'Hide password'**
  String get cameraWifiHidePassword;

  /// No description provided for @cameraWifiNameProblem.
  ///
  /// In en, this message translates to:
  /// **'Up to 32 characters'**
  String get cameraWifiNameProblem;

  /// No description provided for @cameraWifiPasswordProblem.
  ///
  /// In en, this message translates to:
  /// **'8 to 63 characters'**
  String get cameraWifiPasswordProblem;

  /// No description provided for @cameraWifiJoin.
  ///
  /// In en, this message translates to:
  /// **'Join'**
  String get cameraWifiJoin;

  /// No description provided for @cameraWifiConfirmTitle.
  ///
  /// In en, this message translates to:
  /// **'Switch network?'**
  String get cameraWifiConfirmTitle;

  /// No description provided for @cameraWifiConfirmHelper.
  ///
  /// In en, this message translates to:
  /// **'The camera goes offline for a moment'**
  String get cameraWifiConfirmHelper;

  /// No description provided for @cameraWifiConfirmAction.
  ///
  /// In en, this message translates to:
  /// **'Switch'**
  String get cameraWifiConfirmAction;

  /// No description provided for @cameraWifiTrying.
  ///
  /// In en, this message translates to:
  /// **'Trying {ssid}'**
  String cameraWifiTrying(String ssid);

  /// No description provided for @cameraWifiTryingHelper.
  ///
  /// In en, this message translates to:
  /// **'This can take a minute'**
  String get cameraWifiTryingHelper;

  /// No description provided for @cameraWifiSwitching.
  ///
  /// In en, this message translates to:
  /// **'Joining {ssid}'**
  String cameraWifiSwitching(String ssid);

  /// No description provided for @cameraWifiSwitchingHelper.
  ///
  /// In en, this message translates to:
  /// **'Back online in a minute'**
  String get cameraWifiSwitchingHelper;

  /// No description provided for @cameraWifiJoined.
  ///
  /// In en, this message translates to:
  /// **'On {ssid} now'**
  String cameraWifiJoined(String ssid);

  /// No description provided for @cameraWifiJoinedHelper.
  ///
  /// In en, this message translates to:
  /// **'Found at {address}'**
  String cameraWifiJoinedHelper(String address);

  /// No description provided for @cameraWifiStayed.
  ///
  /// In en, this message translates to:
  /// **'Still on {ssid}'**
  String cameraWifiStayed(String ssid);

  /// No description provided for @cameraWifiStayedHelper.
  ///
  /// In en, this message translates to:
  /// **'It didn\'t take the new network'**
  String get cameraWifiStayedHelper;

  /// No description provided for @cameraWifiSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved for later'**
  String get cameraWifiSaved;

  /// No description provided for @cameraWifiSavedHelper.
  ///
  /// In en, this message translates to:
  /// **'It stays on its cable'**
  String get cameraWifiSavedHelper;

  /// No description provided for @cameraWifiLost.
  ///
  /// In en, this message translates to:
  /// **'Camera not found'**
  String get cameraWifiLost;

  /// No description provided for @cameraWifiLostHelper.
  ///
  /// In en, this message translates to:
  /// **'Is your hub on {ssid}?'**
  String cameraWifiLostHelper(String ssid);

  /// No description provided for @cameraWifiLostHelperPhone.
  ///
  /// In en, this message translates to:
  /// **'Is this phone on {ssid}?'**
  String cameraWifiLostHelperPhone(String ssid);

  /// No description provided for @cameraWifiTestFailed.
  ///
  /// In en, this message translates to:
  /// **'It couldn\'t join that network'**
  String get cameraWifiTestFailed;

  /// No description provided for @cameraWifiCantFollow.
  ///
  /// In en, this message translates to:
  /// **'The hub couldn\'t follow it'**
  String get cameraWifiCantFollow;

  /// No description provided for @cameraWifiCantFollowPhone.
  ///
  /// In en, this message translates to:
  /// **'This phone couldn\'t follow it'**
  String get cameraWifiCantFollowPhone;

  /// No description provided for @camerasPasswordHelperPhone.
  ///
  /// In en, this message translates to:
  /// **'It stays on this phone'**
  String get camerasPasswordHelperPhone;

  /// No description provided for @camerasSettings.
  ///
  /// In en, this message translates to:
  /// **'Camera settings'**
  String get camerasSettings;

  /// No description provided for @camerasEditGroup.
  ///
  /// In en, this message translates to:
  /// **'Edit'**
  String get camerasEditGroup;

  /// No description provided for @camerasGroupsOf.
  ///
  /// In en, this message translates to:
  /// **'Groups for {name}'**
  String camerasGroupsOf(String name);

  /// No description provided for @camerasGroupsHelper.
  ///
  /// In en, this message translates to:
  /// **'Cameras in a shared group are shared too'**
  String get camerasGroupsHelper;

  /// No description provided for @camerasNoGroups.
  ///
  /// In en, this message translates to:
  /// **'None'**
  String get camerasNoGroups;

  /// No description provided for @camerasGroupCount.
  ///
  /// In en, this message translates to:
  /// **'{count} groups'**
  String camerasGroupCount(int count);

  /// No description provided for @camerasOnTheCamera.
  ///
  /// In en, this message translates to:
  /// **'On the camera'**
  String get camerasOnTheCamera;

  /// No description provided for @camerasOnTheCameraHint.
  ///
  /// In en, this message translates to:
  /// **'Lights, storage, network and more'**
  String get camerasOnTheCameraHint;

  /// No description provided for @camerasRecordingSection.
  ///
  /// In en, this message translates to:
  /// **'Recording'**
  String get camerasRecordingSection;

  /// No description provided for @camerasDetectionSection.
  ///
  /// In en, this message translates to:
  /// **'Detection and privacy'**
  String get camerasDetectionSection;

  /// No description provided for @camerasControlsSection.
  ///
  /// In en, this message translates to:
  /// **'Controls'**
  String get camerasControlsSection;

  /// No description provided for @camerasAdvancedSection.
  ///
  /// In en, this message translates to:
  /// **'Advanced'**
  String get camerasAdvancedSection;

  /// No description provided for @camerasSomeMissing.
  ///
  /// In en, this message translates to:
  /// **'Some settings aren\'t on this camera'**
  String get camerasSomeMissing;

  /// No description provided for @camerasManagersOnly.
  ///
  /// In en, this message translates to:
  /// **'Only owners and admins change these'**
  String get camerasManagersOnly;

  /// No description provided for @camerasRemoveCamera.
  ///
  /// In en, this message translates to:
  /// **'Remove camera'**
  String get camerasRemoveCamera;

  /// No description provided for @camerasRemoveHelper.
  ///
  /// In en, this message translates to:
  /// **'Its clips and history go too'**
  String get camerasRemoveHelper;

  /// No description provided for @camerasAdd.
  ///
  /// In en, this message translates to:
  /// **'Add camera'**
  String get camerasAdd;

  /// No description provided for @camerasEmptyTitle.
  ///
  /// In en, this message translates to:
  /// **'No cameras yet'**
  String get camerasEmptyTitle;

  /// No description provided for @camerasEmptyOwner.
  ///
  /// In en, this message translates to:
  /// **'Add one from your network'**
  String get camerasEmptyOwner;

  /// No description provided for @camerasEmptyMember.
  ///
  /// In en, this message translates to:
  /// **'Ask the owner to add one'**
  String get camerasEmptyMember;

  /// Cameras with none yet: the network scan runs in place
  ///
  /// In en, this message translates to:
  /// **'Looking on your network'**
  String get camerasEmptyLooking;

  /// Cameras with none yet: above the cameras the scan found, tap one to add it
  ///
  /// In en, this message translates to:
  /// **'Found on your network'**
  String get camerasEmptyFound;

  /// No description provided for @camerasFailedHelper.
  ///
  /// In en, this message translates to:
  /// **'Check you\'re on your home Wi-Fi'**
  String get camerasFailedHelper;

  /// No description provided for @camerasOffline.
  ///
  /// In en, this message translates to:
  /// **'Offline'**
  String get camerasOffline;

  /// No description provided for @camerasConnecting.
  ///
  /// In en, this message translates to:
  /// **'Connecting'**
  String get camerasConnecting;

  /// No description provided for @camerasAuthFailed.
  ///
  /// In en, this message translates to:
  /// **'Password changed'**
  String get camerasAuthFailed;

  /// No description provided for @camerasPrivacy.
  ///
  /// In en, this message translates to:
  /// **'Privacy on'**
  String get camerasPrivacy;

  /// No description provided for @camerasQuiet.
  ///
  /// In en, this message translates to:
  /// **'All quiet'**
  String get camerasQuiet;

  /// No description provided for @camerasSwitchHub.
  ///
  /// In en, this message translates to:
  /// **'Switch home'**
  String get camerasSwitchHub;

  /// No description provided for @camerasAddTitle.
  ///
  /// In en, this message translates to:
  /// **'Add a camera'**
  String get camerasAddTitle;

  /// No description provided for @camerasSearching.
  ///
  /// In en, this message translates to:
  /// **'Looking for cameras'**
  String get camerasSearching;

  /// No description provided for @camerasFound.
  ///
  /// In en, this message translates to:
  /// **'On your network'**
  String get camerasFound;

  /// No description provided for @camerasScanAgain.
  ///
  /// In en, this message translates to:
  /// **'Scan again'**
  String get camerasScanAgain;

  /// No description provided for @camerasNoneFound.
  ///
  /// In en, this message translates to:
  /// **'No new cameras found'**
  String get camerasNoneFound;

  /// No description provided for @camerasUnknown.
  ///
  /// In en, this message translates to:
  /// **'Camera'**
  String get camerasUnknown;

  /// No description provided for @camerasAlreadyAdded.
  ///
  /// In en, this message translates to:
  /// **'Added'**
  String get camerasAlreadyAdded;

  /// No description provided for @camerasManual.
  ///
  /// In en, this message translates to:
  /// **'Or type its address'**
  String get camerasManual;

  /// No description provided for @camerasAddressHint.
  ///
  /// In en, this message translates to:
  /// **'192.168.1.50'**
  String get camerasAddressHint;

  /// No description provided for @camerasAddressInvalid.
  ///
  /// In en, this message translates to:
  /// **'That\'s not an address'**
  String get camerasAddressInvalid;

  /// No description provided for @camerasContinue.
  ///
  /// In en, this message translates to:
  /// **'Continue'**
  String get camerasContinue;

  /// No description provided for @camerasPasswordTitle.
  ///
  /// In en, this message translates to:
  /// **'Camera password'**
  String get camerasPasswordTitle;

  /// No description provided for @camerasPasswordHelper.
  ///
  /// In en, this message translates to:
  /// **'It stays on your hub'**
  String get camerasPasswordHelper;

  /// No description provided for @camerasUsername.
  ///
  /// In en, this message translates to:
  /// **'Username'**
  String get camerasUsername;

  /// No description provided for @camerasPassword.
  ///
  /// In en, this message translates to:
  /// **'Password'**
  String get camerasPassword;

  /// No description provided for @camerasPasswordResetHint.
  ///
  /// In en, this message translates to:
  /// **'Blank on a reset camera'**
  String get camerasPasswordResetHint;

  /// No description provided for @camerasShowPassword.
  ///
  /// In en, this message translates to:
  /// **'Show password'**
  String get camerasShowPassword;

  /// No description provided for @camerasHidePassword.
  ///
  /// In en, this message translates to:
  /// **'Hide password'**
  String get camerasHidePassword;

  /// No description provided for @camerasNameOptional.
  ///
  /// In en, this message translates to:
  /// **'Optional name'**
  String get camerasNameOptional;

  /// No description provided for @camerasAdding.
  ///
  /// In en, this message translates to:
  /// **'Adding {host}'**
  String camerasAdding(String host);

  /// No description provided for @camerasAddingHelper.
  ///
  /// In en, this message translates to:
  /// **'This takes a few seconds'**
  String get camerasAddingHelper;

  /// No description provided for @camerasOther.
  ///
  /// In en, this message translates to:
  /// **'Other camera'**
  String get camerasOther;

  /// No description provided for @camerasRtspTitle.
  ///
  /// In en, this message translates to:
  /// **'Camera stream'**
  String get camerasRtspTitle;

  /// No description provided for @camerasRtspHelper.
  ///
  /// In en, this message translates to:
  /// **'Login goes below, not in the link'**
  String get camerasRtspHelper;

  /// No description provided for @camerasRtspMain.
  ///
  /// In en, this message translates to:
  /// **'Stream link'**
  String get camerasRtspMain;

  /// No description provided for @camerasRtspHint.
  ///
  /// In en, this message translates to:
  /// **'rtsp://192.168.1.20:554/stream1'**
  String get camerasRtspHint;

  /// No description provided for @camerasRtspSub.
  ///
  /// In en, this message translates to:
  /// **'Optional small stream'**
  String get camerasRtspSub;

  /// No description provided for @camerasRtspInvalid.
  ///
  /// In en, this message translates to:
  /// **'Starts with rtsp://'**
  String get camerasRtspInvalid;

  /// No description provided for @camerasReady.
  ///
  /// In en, this message translates to:
  /// **'{name} is ready'**
  String camerasReady(String name);

  /// No description provided for @camerasChooseTitle.
  ///
  /// In en, this message translates to:
  /// **'Choose cameras'**
  String get camerasChooseTitle;

  /// No description provided for @camerasChooseHelper.
  ///
  /// In en, this message translates to:
  /// **'Each one becomes its own camera'**
  String get camerasChooseHelper;

  /// No description provided for @camerasChooseAll.
  ///
  /// In en, this message translates to:
  /// **'Select all'**
  String get camerasChooseAll;

  /// No description provided for @camerasChooseNone.
  ///
  /// In en, this message translates to:
  /// **'Clear'**
  String get camerasChooseNone;

  /// No description provided for @camerasChooseEmpty.
  ///
  /// In en, this message translates to:
  /// **'No cameras to add'**
  String get camerasChooseEmpty;

  /// No description provided for @camerasChannelBattery.
  ///
  /// In en, this message translates to:
  /// **'Battery'**
  String get camerasChannelBattery;

  /// No description provided for @camerasChannelPtz.
  ///
  /// In en, this message translates to:
  /// **'Pan & tilt'**
  String get camerasChannelPtz;

  /// No description provided for @camerasAddSelected.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{Add} other{Add {count}}}'**
  String camerasAddSelected(int count);

  /// No description provided for @camerasAddingMany.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Adding 1 camera} other{Adding {count} cameras}}'**
  String camerasAddingMany(int count);

  /// No description provided for @camerasReadyMany.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera ready} other{{count} cameras ready}}'**
  String camerasReadyMany(int count);

  /// Add camera's last step in Phone only on a phone (owner, 2026-12-05): no hub, so no alerts with the app closed; Hub setup sits under it
  ///
  /// In en, this message translates to:
  /// **'Alerts only while Camstead is open'**
  String get camerasPhoneOnlyLimit;

  /// Main button once a camera is added: opens its live view (the live grid after several)
  ///
  /// In en, this message translates to:
  /// **'Watch live'**
  String get camerasWatchLive;

  /// No description provided for @camerasSomeFailed.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 couldn\'t be added} other{{count} couldn\'t be added}}'**
  String camerasSomeFailed(int count);

  /// No description provided for @camerasNewCamera.
  ///
  /// In en, this message translates to:
  /// **'New camera'**
  String get camerasNewCamera;

  /// No description provided for @camerasNewCameraHelper.
  ///
  /// In en, this message translates to:
  /// **'Not on your Wi-Fi yet? Set it up here'**
  String get camerasNewCameraHelper;

  /// No description provided for @camerasStickerTitle.
  ///
  /// In en, this message translates to:
  /// **'Scan its sticker'**
  String get camerasStickerTitle;

  /// No description provided for @camerasStickerHelper.
  ///
  /// In en, this message translates to:
  /// **'The QR code under the camera'**
  String get camerasStickerHelper;

  /// No description provided for @camerasStickerCode.
  ///
  /// In en, this message translates to:
  /// **'Or type its last 4 characters'**
  String get camerasStickerCode;

  /// No description provided for @camerasStickerBad.
  ///
  /// In en, this message translates to:
  /// **'That\'s not a camera sticker'**
  String get camerasStickerBad;

  /// No description provided for @camerasStickerTypeInstead.
  ///
  /// In en, this message translates to:
  /// **'Type its last 4 characters below'**
  String get camerasStickerTypeInstead;

  /// No description provided for @camerasWifiTitle.
  ///
  /// In en, this message translates to:
  /// **'Your Wi-Fi'**
  String get camerasWifiTitle;

  /// No description provided for @camerasWifiHelper.
  ///
  /// In en, this message translates to:
  /// **'The camera joins this network'**
  String get camerasWifiHelper;

  /// No description provided for @camerasWifiName.
  ///
  /// In en, this message translates to:
  /// **'Wi-Fi name'**
  String get camerasWifiName;

  /// No description provided for @camerasWifiPassword.
  ///
  /// In en, this message translates to:
  /// **'Wi-Fi password'**
  String get camerasWifiPassword;

  /// New camera, Wi-Fi step: shows the QR code with the network that the camera scans to join it
  ///
  /// In en, this message translates to:
  /// **'Show code'**
  String get camerasMakeCode;

  /// One line under Show code on the new camera's Wi-Fi step
  ///
  /// In en, this message translates to:
  /// **'The camera scans it'**
  String get camerasMakeCodeHelper;

  /// No description provided for @camerasWifiEmptySsid.
  ///
  /// In en, this message translates to:
  /// **'Type your Wi-Fi name'**
  String get camerasWifiEmptySsid;

  /// No description provided for @camerasWifiSsidTooLong.
  ///
  /// In en, this message translates to:
  /// **'That Wi-Fi name is too long'**
  String get camerasWifiSsidTooLong;

  /// No description provided for @camerasWifiPasswordTooLong.
  ///
  /// In en, this message translates to:
  /// **'That password is too long'**
  String get camerasWifiPasswordTooLong;

  /// No description provided for @camerasWifiNotLatin1.
  ///
  /// In en, this message translates to:
  /// **'The camera can\'t read a character in it'**
  String get camerasWifiNotLatin1;

  /// No description provided for @camerasWifiUnsupported.
  ///
  /// In en, this message translates to:
  /// **'The camera can\'t read < or >'**
  String get camerasWifiUnsupported;

  /// No description provided for @camerasWifiUnavailable.
  ///
  /// In en, this message translates to:
  /// **'This phone can\'t make the code'**
  String get camerasWifiUnavailable;

  /// No description provided for @camerasCodeTitle.
  ///
  /// In en, this message translates to:
  /// **'Show it to the camera'**
  String get camerasCodeTitle;

  /// No description provided for @camerasCodeFor.
  ///
  /// In en, this message translates to:
  /// **'Camera {code} · {ssid}'**
  String camerasCodeFor(String code, String ssid);

  /// No description provided for @camerasCodeQr.
  ///
  /// In en, this message translates to:
  /// **'Wi-Fi code for the camera'**
  String get camerasCodeQr;

  /// No description provided for @camerasCodeStepUnplug.
  ///
  /// In en, this message translates to:
  /// **'Unplug the camera'**
  String get camerasCodeStepUnplug;

  /// No description provided for @camerasCodeStepHold.
  ///
  /// In en, this message translates to:
  /// **'Hold this 20 cm from its lens'**
  String get camerasCodeStepHold;

  /// No description provided for @camerasCodeStepPower.
  ///
  /// In en, this message translates to:
  /// **'Plug it in and wait a minute'**
  String get camerasCodeStepPower;

  /// No description provided for @camerasCodeFind.
  ///
  /// In en, this message translates to:
  /// **'Find it'**
  String get camerasCodeFind;

  /// No description provided for @camerasCodeEdit.
  ///
  /// In en, this message translates to:
  /// **'Edit Wi-Fi'**
  String get camerasCodeEdit;

  /// No description provided for @camerasSetUp.
  ///
  /// In en, this message translates to:
  /// **'Set up'**
  String get camerasSetUp;

  /// No description provided for @camerasBleTitle.
  ///
  /// In en, this message translates to:
  /// **'Setting up'**
  String get camerasBleTitle;

  /// No description provided for @camerasBleHelper.
  ///
  /// In en, this message translates to:
  /// **'Over Bluetooth'**
  String get camerasBleHelper;

  /// No description provided for @camerasBleScanning.
  ///
  /// In en, this message translates to:
  /// **'Looking for the camera'**
  String get camerasBleScanning;

  /// No description provided for @camerasBleConnecting.
  ///
  /// In en, this message translates to:
  /// **'Connecting'**
  String get camerasBleConnecting;

  /// No description provided for @camerasBleHandshake.
  ///
  /// In en, this message translates to:
  /// **'Securing the link'**
  String get camerasBleHandshake;

  /// No description provided for @camerasBleSending.
  ///
  /// In en, this message translates to:
  /// **'Sending your Wi-Fi'**
  String get camerasBleSending;

  /// No description provided for @camerasBleTrying.
  ///
  /// In en, this message translates to:
  /// **'Your camera is trying your Wi-Fi'**
  String get camerasBleTrying;

  /// No description provided for @camerasBleRejected.
  ///
  /// In en, this message translates to:
  /// **'It couldn\'t join. Check the password.'**
  String get camerasBleRejected;

  /// No description provided for @camerasBleOff.
  ///
  /// In en, this message translates to:
  /// **'Turn on Bluetooth and try again'**
  String get camerasBleOff;

  /// No description provided for @camerasBleDenied.
  ///
  /// In en, this message translates to:
  /// **'Camstead needs Bluetooth to set it up'**
  String get camerasBleDenied;

  /// No description provided for @camerasBleNotFound.
  ///
  /// In en, this message translates to:
  /// **'No camera found. Reset it and keep it close.'**
  String get camerasBleNotFound;

  /// No description provided for @camerasBleFailed.
  ///
  /// In en, this message translates to:
  /// **'That didn\'t work'**
  String get camerasBleFailed;

  /// No description provided for @camerasBleRetry.
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get camerasBleRetry;

  /// No description provided for @camerasBleUseQr.
  ///
  /// In en, this message translates to:
  /// **'Use QR'**
  String get camerasBleUseQr;

  /// No description provided for @camerasWifiThisPhone.
  ///
  /// In en, this message translates to:
  /// **'This phone\'s Wi-Fi'**
  String get camerasWifiThisPhone;

  /// No description provided for @camerasWifiChange.
  ///
  /// In en, this message translates to:
  /// **'Change'**
  String get camerasWifiChange;

  /// No description provided for @camerasWifiChecking.
  ///
  /// In en, this message translates to:
  /// **'Finding your Wi-Fi'**
  String get camerasWifiChecking;

  /// No description provided for @camerasWifiAllowLocation.
  ///
  /// In en, this message translates to:
  /// **'Allow location to fill it in'**
  String get camerasWifiAllowLocation;

  /// No description provided for @camerasWifiDetect.
  ///
  /// In en, this message translates to:
  /// **'Detect Wi-Fi'**
  String get camerasWifiDetect;

  /// No description provided for @camerasWifiOpenSettings.
  ///
  /// In en, this message translates to:
  /// **'Open settings'**
  String get camerasWifiOpenSettings;

  /// No description provided for @camerasJoinTitle.
  ///
  /// In en, this message translates to:
  /// **'Joining your Wi-Fi'**
  String get camerasJoinTitle;

  /// No description provided for @camerasJoinHelper.
  ///
  /// In en, this message translates to:
  /// **'Keep the camera plugged in'**
  String get camerasJoinHelper;

  /// No description provided for @camerasJoinLooking.
  ///
  /// In en, this message translates to:
  /// **'Looking for it on your network'**
  String get camerasJoinLooking;

  /// No description provided for @camerasJoinAdding.
  ///
  /// In en, this message translates to:
  /// **'Adding your camera'**
  String get camerasJoinAdding;

  /// No description provided for @camerasJoinNotFound.
  ///
  /// In en, this message translates to:
  /// **'It didn\'t show up on your Wi-Fi'**
  String get camerasJoinNotFound;

  /// No description provided for @camerasJoinNoHub.
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach the hub'**
  String get camerasJoinNoHub;

  /// No description provided for @camerasJoinLookAgain.
  ///
  /// In en, this message translates to:
  /// **'Look again'**
  String get camerasJoinLookAgain;

  /// Cameras home, the status line under the title: the cameras online
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera watching} other{{count} cameras watching}}'**
  String camerasStatusWatching(int count);

  /// Cameras home, the status line: cameras that don't answer (opens What's on)
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera offline} other{{count} cameras offline}}'**
  String camerasStatusOffline(int count);

  /// No description provided for @camerasStatusNone.
  ///
  /// In en, this message translates to:
  /// **'No cameras yet'**
  String get camerasStatusNone;

  /// Cameras home, the status line when this phone doesn't allow notifications (not the home's Home/Away mode): Turn on fixes it
  ///
  /// In en, this message translates to:
  /// **'Notifications off on this phone'**
  String get camerasStatusDeviceOff;

  /// The same on a computer
  ///
  /// In en, this message translates to:
  /// **'Notifications off on this computer'**
  String get camerasStatusDeviceOffComputer;

  /// Add camera, the login form for a Tapo found on the network: its login is the Camera Account made in the Tapo app (Advanced → Camera Account), never admin
  ///
  /// In en, this message translates to:
  /// **'Use its Tapo Camera Account'**
  String get camerasTapoAccountHint;

  /// Beside camerasTapoAccountHint: opens Tapo's Get it ready steps
  ///
  /// In en, this message translates to:
  /// **'Show how'**
  String get camerasTapoGuide;

  /// Cameras home, the status line's button when alerts are off: explains, then turns alerts on
  ///
  /// In en, this message translates to:
  /// **'Turn on'**
  String get camerasStatusTurnOn;

  /// Sheet from the home status line: cameras, alerts, Home or Away, away from home
  ///
  /// In en, this message translates to:
  /// **'What\'s on'**
  String get camerasWhatsOn;

  /// No description provided for @camerasWhatsOnCameras.
  ///
  /// In en, this message translates to:
  /// **'Cameras'**
  String get camerasWhatsOnCameras;

  /// No description provided for @camerasWhatsOnAlerts.
  ///
  /// In en, this message translates to:
  /// **'Alerts'**
  String get camerasWhatsOnAlerts;

  /// No description provided for @camerasWhatsOnAway.
  ///
  /// In en, this message translates to:
  /// **'Away from home'**
  String get camerasWhatsOnAway;

  /// No description provided for @camerasWhatsOnOn.
  ///
  /// In en, this message translates to:
  /// **'On'**
  String get camerasWhatsOnOn;

  /// No description provided for @camerasWhatsOnOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get camerasWhatsOnOff;

  /// What's on, Alerts row: the phone doesn't allow alerts (Away is on)
  ///
  /// In en, this message translates to:
  /// **'Off on this phone'**
  String get camerasWhatsOnPhoneOff;

  /// What's on, Alerts row: the computer doesn't allow notifications
  ///
  /// In en, this message translates to:
  /// **'Off on this computer'**
  String get camerasWhatsOnComputerOff;

  /// What's on, Cameras row
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 watching} other{{count} watching}}'**
  String camerasWhatsOnAllOnline(int count);

  /// Cameras home in demo mode: a slim banner with Set up (leaves the demo)
  ///
  /// In en, this message translates to:
  /// **'This is a demo'**
  String get camerasDemoBanner;

  /// No description provided for @camerasDemoSetUp.
  ///
  /// In en, this message translates to:
  /// **'Set up'**
  String get camerasDemoSetUp;

  /// No description provided for @camerasKindFirst.
  ///
  /// In en, this message translates to:
  /// **'{kind, select, person{People} visitor{Visitors} pet{Pets} vehicle{Cars} cry{Crying} sound{Loud sounds} other{Motion}}'**
  String camerasKindFirst(String kind);

  /// No description provided for @camerasKindRest.
  ///
  /// In en, this message translates to:
  /// **'{kind, select, person{people} visitor{visitors} pet{pets} vehicle{cars} cry{crying} sound{loud sounds} other{motion}}'**
  String camerasKindRest(String kind);

  /// No description provided for @camerasKindsTwo.
  ///
  /// In en, this message translates to:
  /// **'{first}, {second}'**
  String camerasKindsTwo(String first, String second);

  /// No description provided for @camerasKindsMore.
  ///
  /// In en, this message translates to:
  /// **'{first} and {n} more'**
  String camerasKindsMore(String first, int n);

  /// No description provided for @camerasOn.
  ///
  /// In en, this message translates to:
  /// **'On'**
  String get camerasOn;

  /// No description provided for @camerasOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get camerasOff;

  /// No description provided for @camerasOfflineTitle.
  ///
  /// In en, this message translates to:
  /// **'Camera offline'**
  String get camerasOfflineTitle;

  /// No description provided for @camerasOfflineReason.
  ///
  /// In en, this message translates to:
  /// **'The hub can\'t reach it'**
  String get camerasOfflineReason;

  /// No description provided for @camerasOfflineReasonPhone.
  ///
  /// In en, this message translates to:
  /// **'This phone can\'t reach it'**
  String get camerasOfflineReasonPhone;

  /// No description provided for @camerasOfflineReasonComputer.
  ///
  /// In en, this message translates to:
  /// **'This computer can\'t reach it'**
  String get camerasOfflineReasonComputer;

  /// No description provided for @camerasOfflinePower.
  ///
  /// In en, this message translates to:
  /// **'Is it plugged in?'**
  String get camerasOfflinePower;

  /// No description provided for @camerasOfflineWifi.
  ///
  /// In en, this message translates to:
  /// **'Is it on your Wi-Fi?'**
  String get camerasOfflineWifi;

  /// No description provided for @camerasOfflineCheck.
  ///
  /// In en, this message translates to:
  /// **'Check it'**
  String get camerasOfflineCheck;

  /// No description provided for @camerasOfflineStill.
  ///
  /// In en, this message translates to:
  /// **'Still offline'**
  String get camerasOfflineStill;

  /// No description provided for @camerasOfflineBack.
  ///
  /// In en, this message translates to:
  /// **'{camera} is back'**
  String camerasOfflineBack(String camera);

  /// No description provided for @camerasRoomFrontDoor.
  ///
  /// In en, this message translates to:
  /// **'Front door'**
  String get camerasRoomFrontDoor;

  /// No description provided for @camerasRoomBackyard.
  ///
  /// In en, this message translates to:
  /// **'Backyard'**
  String get camerasRoomBackyard;

  /// No description provided for @camerasRoomLiving.
  ///
  /// In en, this message translates to:
  /// **'Living room'**
  String get camerasRoomLiving;

  /// No description provided for @camerasRoomGarage.
  ///
  /// In en, this message translates to:
  /// **'Garage'**
  String get camerasRoomGarage;

  /// No description provided for @camerasRoomBaby.
  ///
  /// In en, this message translates to:
  /// **'Baby\'s room'**
  String get camerasRoomBaby;

  /// No description provided for @cardTitle.
  ///
  /// In en, this message translates to:
  /// **'SD card'**
  String get cardTitle;

  /// No description provided for @cardHint.
  ///
  /// In en, this message translates to:
  /// **'Recording, schedule, space'**
  String get cardHint;

  /// No description provided for @cardUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This camera has no card slot'**
  String get cardUnsupported;

  /// No description provided for @cardStateReady.
  ///
  /// In en, this message translates to:
  /// **'Ready'**
  String get cardStateReady;

  /// No description provided for @cardStateUnformatted.
  ///
  /// In en, this message translates to:
  /// **'Needs formatting'**
  String get cardStateUnformatted;

  /// No description provided for @cardStateUnmounted.
  ///
  /// In en, this message translates to:
  /// **'Can\'t be used'**
  String get cardStateUnmounted;

  /// No description provided for @cardStateNone.
  ///
  /// In en, this message translates to:
  /// **'No card'**
  String get cardStateNone;

  /// No description provided for @cardReadyHint.
  ///
  /// In en, this message translates to:
  /// **'Recording to the card'**
  String get cardReadyHint;

  /// No description provided for @cardUnformattedHint.
  ///
  /// In en, this message translates to:
  /// **'It can\'t record until it\'s formatted'**
  String get cardUnformattedHint;

  /// No description provided for @cardUnmountedHint.
  ///
  /// In en, this message translates to:
  /// **'The camera can\'t read this card'**
  String get cardUnmountedHint;

  /// No description provided for @cardNoneHint.
  ///
  /// In en, this message translates to:
  /// **'Put a card in to record on the camera'**
  String get cardNoneHint;

  /// No description provided for @cardUsed.
  ///
  /// In en, this message translates to:
  /// **'{used} of {total} GiB used'**
  String cardUsed(String used, String total);

  /// No description provided for @cardFree.
  ///
  /// In en, this message translates to:
  /// **'{free} GiB free'**
  String cardFree(String free);

  /// No description provided for @cardSize.
  ///
  /// In en, this message translates to:
  /// **'{total} GiB card'**
  String cardSize(String total);

  /// No description provided for @cardOverwrite.
  ///
  /// In en, this message translates to:
  /// **'Overwrite when full'**
  String get cardOverwrite;

  /// No description provided for @cardOverwriteOn.
  ///
  /// In en, this message translates to:
  /// **'Deletes the oldest recordings'**
  String get cardOverwriteOn;

  /// No description provided for @cardOverwriteOff.
  ///
  /// In en, this message translates to:
  /// **'Stops recording when full'**
  String get cardOverwriteOff;

  /// No description provided for @cardStreams.
  ///
  /// In en, this message translates to:
  /// **'Records'**
  String get cardStreams;

  /// No description provided for @cardStreamsBoth.
  ///
  /// In en, this message translates to:
  /// **'HD and Standard'**
  String get cardStreamsBoth;

  /// No description provided for @cardStreamsMain.
  ///
  /// In en, this message translates to:
  /// **'HD'**
  String get cardStreamsMain;

  /// No description provided for @cardStreamsSub.
  ///
  /// In en, this message translates to:
  /// **'Standard'**
  String get cardStreamsSub;

  /// No description provided for @cardFormat.
  ///
  /// In en, this message translates to:
  /// **'Format'**
  String get cardFormat;

  /// No description provided for @cardFormatHint.
  ///
  /// In en, this message translates to:
  /// **'Erases every recording on the card'**
  String get cardFormatHint;

  /// No description provided for @cardFormatOwnerOnly.
  ///
  /// In en, this message translates to:
  /// **'Only the owner formats the card'**
  String get cardFormatOwnerOnly;

  /// No description provided for @cardFormatConfirm1.
  ///
  /// In en, this message translates to:
  /// **'Format this card?'**
  String get cardFormatConfirm1;

  /// No description provided for @cardFormatConfirm1Helper.
  ///
  /// In en, this message translates to:
  /// **'Every recording on it is erased.'**
  String get cardFormatConfirm1Helper;

  /// No description provided for @cardContinue.
  ///
  /// In en, this message translates to:
  /// **'Continue'**
  String get cardContinue;

  /// No description provided for @cardFormatConfirm2.
  ///
  /// In en, this message translates to:
  /// **'Erase all recordings?'**
  String get cardFormatConfirm2;

  /// No description provided for @cardFormatConfirm2Helper.
  ///
  /// In en, this message translates to:
  /// **'This can\'t be undone.'**
  String get cardFormatConfirm2Helper;

  /// No description provided for @cardFormatHold.
  ///
  /// In en, this message translates to:
  /// **'Erase all'**
  String get cardFormatHold;

  /// No description provided for @cardFormatHoldHint.
  ///
  /// In en, this message translates to:
  /// **'Hold to format'**
  String get cardFormatHoldHint;

  /// No description provided for @cardFormatting.
  ///
  /// In en, this message translates to:
  /// **'Formatting…'**
  String get cardFormatting;

  /// No description provided for @cardFormattingHint.
  ///
  /// In en, this message translates to:
  /// **'This can take a few minutes'**
  String get cardFormattingHint;

  /// No description provided for @cardFormatted.
  ///
  /// In en, this message translates to:
  /// **'Card formatted'**
  String get cardFormatted;

  /// No description provided for @cardSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get cardSaved;

  /// No description provided for @cardChanged.
  ///
  /// In en, this message translates to:
  /// **'The card changed. Showing the latest'**
  String get cardChanged;

  /// No description provided for @cardFormatOffline.
  ///
  /// In en, this message translates to:
  /// **'No answer. It may still be formatting'**
  String get cardFormatOffline;

  /// No description provided for @cardActivityFormatted.
  ///
  /// In en, this message translates to:
  /// **'Formatted the card in {subject}'**
  String cardActivityFormatted(String subject);

  /// SD card page: header over the camera's own recording settings (on/off, around the clock, before and after events)
  ///
  /// In en, this message translates to:
  /// **'Recording'**
  String get cardPageRecording;

  /// SD card page: header over the card's week, hour by hour, per trigger
  ///
  /// In en, this message translates to:
  /// **'Schedule'**
  String get cardPageWeek;

  /// SD card page: header over what the card does when full and what it records
  ///
  /// In en, this message translates to:
  /// **'Storage'**
  String get cardPageStorage;

  /// Switch: keep the camera's sound in the hub's clips and 24/7 video
  ///
  /// In en, this message translates to:
  /// **'Record audio'**
  String get clipAudioRecord;

  /// No description provided for @clipAudioHint.
  ///
  /// In en, this message translates to:
  /// **'The camera\'s sound in clips and 24/7'**
  String get clipAudioHint;

  /// No description provided for @clipAudioNone.
  ///
  /// In en, this message translates to:
  /// **'The camera sends no audio'**
  String get clipAudioNone;

  /// Helper: the camera's own Record audio (Camera settings, Sounds) is off, so the hub keeps no sound
  ///
  /// In en, this message translates to:
  /// **'The camera\'s Record audio is off'**
  String get clipAudioCameraOff;

  /// Helper: the camera has its own Record audio setting (Camera settings, Sounds), which must be on too
  ///
  /// In en, this message translates to:
  /// **'Also needs the camera\'s Record audio'**
  String get clipAudioFollows;

  /// Under the record button: a manual recording keeps the camera's sound and runs up to this long
  ///
  /// In en, this message translates to:
  /// **'With sound · Up to {minutes} min'**
  String clipAudioRecordHint(int minutes);

  /// Toast: a manual recording reached its time limit and was kept
  ///
  /// In en, this message translates to:
  /// **'Stopped at {minutes} min · Saved'**
  String clipAudioStoppedTime(int minutes);

  /// No description provided for @clipAudioStoppedSize.
  ///
  /// In en, this message translates to:
  /// **'Size limit reached · Saved'**
  String get clipAudioStoppedSize;

  /// No description provided for @clipAudioStoppedDisk.
  ///
  /// In en, this message translates to:
  /// **'The hub\'s disk is full · Saved'**
  String get clipAudioStoppedDisk;

  /// Toast, Phone only: a manual recording stopped because the phone is full and was kept
  ///
  /// In en, this message translates to:
  /// **'This phone is full · Saved'**
  String get clipAudioStoppedDiskPhone;

  /// No description provided for @clipAudioStoppedPrivacy.
  ///
  /// In en, this message translates to:
  /// **'Privacy mode on · Saved'**
  String get clipAudioStoppedPrivacy;

  /// Button: join a span of 24/7 video into one file
  ///
  /// In en, this message translates to:
  /// **'Export'**
  String get clipExportAction;

  /// No description provided for @clipExportTitle.
  ///
  /// In en, this message translates to:
  /// **'Export 24/7 video'**
  String get clipExportTitle;

  /// No description provided for @clipExportFrom.
  ///
  /// In en, this message translates to:
  /// **'From'**
  String get clipExportFrom;

  /// No description provided for @clipExportTo.
  ///
  /// In en, this message translates to:
  /// **'To'**
  String get clipExportTo;

  /// No description provided for @clipExportLength.
  ///
  /// In en, this message translates to:
  /// **'Length'**
  String get clipExportLength;

  /// Helper: an export spans at most an hour, joined into one file
  ///
  /// In en, this message translates to:
  /// **'Up to 1 hour, in one file'**
  String get clipExportCap;

  /// No description provided for @clipExportPreparing.
  ///
  /// In en, this message translates to:
  /// **'Joining the minutes…'**
  String get clipExportPreparing;

  /// No description provided for @clipExportDownloading.
  ///
  /// In en, this message translates to:
  /// **'Downloading…'**
  String get clipExportDownloading;

  /// No description provided for @clipExportReady.
  ///
  /// In en, this message translates to:
  /// **'Ready'**
  String get clipExportReady;

  /// No description provided for @clipExportWithSound.
  ///
  /// In en, this message translates to:
  /// **'With sound'**
  String get clipExportWithSound;

  /// The export skipped gaps in the span (no video then)
  ///
  /// In en, this message translates to:
  /// **'{length} without video left out'**
  String clipExportSkipped(String length);

  /// No description provided for @clipExportNoVideo.
  ///
  /// In en, this message translates to:
  /// **'No 24/7 video in that span'**
  String get clipExportNoVideo;

  /// No description provided for @clipExportDiskFull.
  ///
  /// In en, this message translates to:
  /// **'The hub\'s disk is full'**
  String get clipExportDiskFull;

  /// No description provided for @clipExportBusy.
  ///
  /// In en, this message translates to:
  /// **'Another export is on its way'**
  String get clipExportBusy;

  /// No description provided for @clipExportTooLong.
  ///
  /// In en, this message translates to:
  /// **'Pick up to 1 hour'**
  String get clipExportTooLong;

  /// No description provided for @cloudAiTitle.
  ///
  /// In en, this message translates to:
  /// **'Cloud AI'**
  String get cloudAiTitle;

  /// No description provided for @cloudAiSettingsHint.
  ///
  /// In en, this message translates to:
  /// **'Descriptions, summaries and Ask'**
  String get cloudAiSettingsHint;

  /// No description provided for @cloudAiDescribe.
  ///
  /// In en, this message translates to:
  /// **'Describe events'**
  String get cloudAiDescribe;

  /// No description provided for @cloudAiPrivacyNote.
  ///
  /// In en, this message translates to:
  /// **'Alert pictures go to Anthropic to be described'**
  String get cloudAiPrivacyNote;

  /// No description provided for @cloudAiConsentTitle.
  ///
  /// In en, this message translates to:
  /// **'Use Anthropic\'s AI?'**
  String get cloudAiConsentTitle;

  /// No description provided for @cloudAiConsentHelper.
  ///
  /// In en, this message translates to:
  /// **'Pictures go to Anthropic, never kept by us'**
  String get cloudAiConsentHelper;

  /// No description provided for @cloudAiConsentTurnOn.
  ///
  /// In en, this message translates to:
  /// **'Turn on'**
  String get cloudAiConsentTurnOn;

  /// No description provided for @cloudAiConsentNotNow.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get cloudAiConsentNotNow;

  /// No description provided for @cloudAiOwnerOnly.
  ///
  /// In en, this message translates to:
  /// **'Only the owner can switch this'**
  String get cloudAiOwnerOnly;

  /// No description provided for @cloudAiPausedOnHub.
  ///
  /// In en, this message translates to:
  /// **'Paused until you turn it on again'**
  String get cloudAiPausedOnHub;

  /// No description provided for @cloudAiQuestionsLeft.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{No questions left today} =1{1 question left today} other{{count} questions left today}}'**
  String cloudAiQuestionsLeft(int count);

  /// No description provided for @cloudAiSignInTitle.
  ///
  /// In en, this message translates to:
  /// **'Sign in first'**
  String get cloudAiSignInTitle;

  /// No description provided for @cloudAiSignInHelper.
  ///
  /// In en, this message translates to:
  /// **'Cloud AI belongs to your account'**
  String get cloudAiSignInHelper;

  /// No description provided for @cloudAiOfflineTitle.
  ///
  /// In en, this message translates to:
  /// **'Cloud AI is offline'**
  String get cloudAiOfflineTitle;

  /// No description provided for @cloudAiOfflineHelper.
  ///
  /// In en, this message translates to:
  /// **'Try again in a little while'**
  String get cloudAiOfflineHelper;

  /// No description provided for @cloudAiNotAvailable.
  ///
  /// In en, this message translates to:
  /// **'Not available'**
  String get cloudAiNotAvailable;

  /// No description provided for @cloudAiUpsellTitle.
  ///
  /// In en, this message translates to:
  /// **'Add Cloud AI'**
  String get cloudAiUpsellTitle;

  /// No description provided for @cloudAiAddsDescriptions.
  ///
  /// In en, this message translates to:
  /// **'Descriptions on any hub, phones too'**
  String get cloudAiAddsDescriptions;

  /// No description provided for @cloudAiAddsSummary.
  ///
  /// In en, this message translates to:
  /// **'A summary of each day'**
  String get cloudAiAddsSummary;

  /// No description provided for @cloudAiAddsAsk.
  ///
  /// In en, this message translates to:
  /// **'Ask about your cameras'**
  String get cloudAiAddsAsk;

  /// No description provided for @cloudAiLocalNote.
  ///
  /// In en, this message translates to:
  /// **'Capable hubs still caption events for free without it'**
  String get cloudAiLocalNote;

  /// No description provided for @cloudAiSeePlans.
  ///
  /// In en, this message translates to:
  /// **'See plans'**
  String get cloudAiSeePlans;

  /// No description provided for @cloudAiPlanRequired.
  ///
  /// In en, this message translates to:
  /// **'Your plan has no Cloud AI'**
  String get cloudAiPlanRequired;

  /// No description provided for @cloudAiToday.
  ///
  /// In en, this message translates to:
  /// **'Today'**
  String get cloudAiToday;

  /// No description provided for @cloudAiTodayPending.
  ///
  /// In en, this message translates to:
  /// **'Writing today\'s summary'**
  String get cloudAiTodayPending;

  /// No description provided for @cloudAiTodayNone.
  ///
  /// In en, this message translates to:
  /// **'Nothing to sum up yet'**
  String get cloudAiTodayNone;

  /// No description provided for @cloudAiTodayEvents.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 event} other{{count} events}}'**
  String cloudAiTodayEvents(int count);

  /// No description provided for @cloudAiAsk.
  ///
  /// In en, this message translates to:
  /// **'Ask'**
  String get cloudAiAsk;

  /// No description provided for @cloudAiAskTitle.
  ///
  /// In en, this message translates to:
  /// **'Ask your cameras'**
  String get cloudAiAskTitle;

  /// No description provided for @cloudAiAskEmptyTitle.
  ///
  /// In en, this message translates to:
  /// **'Ask about your days'**
  String get cloudAiAskEmptyTitle;

  /// No description provided for @cloudAiAskEmptyHelper.
  ///
  /// In en, this message translates to:
  /// **'Answers come from the last 30 days'**
  String get cloudAiAskEmptyHelper;

  /// No description provided for @cloudAiAskHint.
  ///
  /// In en, this message translates to:
  /// **'Was anything delivered today?'**
  String get cloudAiAskHint;

  /// No description provided for @cloudAiAskSend.
  ///
  /// In en, this message translates to:
  /// **'Send'**
  String get cloudAiAskSend;

  /// No description provided for @cloudAiAskLimit.
  ///
  /// In en, this message translates to:
  /// **'No questions left today'**
  String get cloudAiAskLimit;

  /// No description provided for @cloudAiDayDescriptions.
  ///
  /// In en, this message translates to:
  /// **'Descriptions today'**
  String get cloudAiDayDescriptions;

  /// No description provided for @cloudAiDayQuestions.
  ///
  /// In en, this message translates to:
  /// **'Questions today'**
  String get cloudAiDayQuestions;

  /// No description provided for @cloudAiDayOf.
  ///
  /// In en, this message translates to:
  /// **'{used} of {cap}'**
  String cloudAiDayOf(int used, int cap);

  /// No description provided for @cloudAiDayResets.
  ///
  /// In en, this message translates to:
  /// **'Starts over at {time}'**
  String cloudAiDayResets(String time);

  /// No description provided for @cloudAiDayLimit.
  ///
  /// In en, this message translates to:
  /// **'No more descriptions today'**
  String get cloudAiDayLimit;

  /// No description provided for @cloudAiMoreADay.
  ///
  /// In en, this message translates to:
  /// **'{count} descriptions a day'**
  String cloudAiMoreADay(int count);

  /// No description provided for @cloudRecordingTitle.
  ///
  /// In en, this message translates to:
  /// **'Cloud recording'**
  String get cloudRecordingTitle;

  /// No description provided for @cloudRecordingSettingsHint.
  ///
  /// In en, this message translates to:
  /// **'Clips kept in Camstead cloud'**
  String get cloudRecordingSettingsHint;

  /// No description provided for @cloudRecordingCameraCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{Off} =1{1 camera} other{{count} cameras}}'**
  String cloudRecordingCameraCount(int count);

  /// No description provided for @cloudRecordingSignInTitle.
  ///
  /// In en, this message translates to:
  /// **'Sign in first'**
  String get cloudRecordingSignInTitle;

  /// No description provided for @cloudRecordingSignInHelper.
  ///
  /// In en, this message translates to:
  /// **'Plans belong to your account'**
  String get cloudRecordingSignInHelper;

  /// No description provided for @cloudRecordingUnavailableTitle.
  ///
  /// In en, this message translates to:
  /// **'Not on this helper'**
  String get cloudRecordingUnavailableTitle;

  /// No description provided for @cloudRecordingUnavailableHelper.
  ///
  /// In en, this message translates to:
  /// **'Your helper doesn\'t offer it'**
  String get cloudRecordingUnavailableHelper;

  /// No description provided for @cloudRecordingCameras.
  ///
  /// In en, this message translates to:
  /// **'Cameras'**
  String get cloudRecordingCameras;

  /// No description provided for @cloudRecordingOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get cloudRecordingOff;

  /// No description provided for @cloudRecordingEndedShort.
  ///
  /// In en, this message translates to:
  /// **'Ended'**
  String get cloudRecordingEndedShort;

  /// No description provided for @cloudRecordingPerMonth.
  ///
  /// In en, this message translates to:
  /// **'{price} a month'**
  String cloudRecordingPerMonth(String price);

  /// No description provided for @cloudRecordingAMonth.
  ///
  /// In en, this message translates to:
  /// **'a month'**
  String get cloudRecordingAMonth;

  /// No description provided for @cloudRecordingWaitingPayment.
  ///
  /// In en, this message translates to:
  /// **'Waiting for payment'**
  String get cloudRecordingWaitingPayment;

  /// No description provided for @cloudRecordingClipsUntil.
  ///
  /// In en, this message translates to:
  /// **'Clips until {date}'**
  String cloudRecordingClipsUntil(String date);

  /// No description provided for @cloudRecordingRecordingNow.
  ///
  /// In en, this message translates to:
  /// **'Uploading now'**
  String get cloudRecordingRecordingNow;

  /// The account's paid bundle (Cloud Unlimited 30, Cloud AI) when its name couldn't be read
  ///
  /// In en, this message translates to:
  /// **'Cloud plan'**
  String get cloudRecordingBundle;

  /// Under the paid bundle's name on the cloud recording page
  ///
  /// In en, this message translates to:
  /// **'{recorded} of {total, plural, =1{1 camera} other{{total} cameras}} recorded'**
  String cloudRecordingBundleCameras(int recorded, int total);

  /// A camera the paid bundle records, at no price of its own
  ///
  /// In en, this message translates to:
  /// **'Included'**
  String get cloudRecordingIncluded;

  /// A camera its owner took out of the paid bundle: not recorded
  ///
  /// In en, this message translates to:
  /// **'Left out'**
  String get cloudRecordingLeftOut;

  /// A camera the plan covers that its hub doesn't record to the cloud yet
  ///
  /// In en, this message translates to:
  /// **'Starting soon'**
  String get cloudRecordingStarting;

  /// Cloud recording page: the plan is paid for, and the hub is taking it (a few seconds)
  ///
  /// In en, this message translates to:
  /// **'Starting on your hub'**
  String get cloudRecordingHubStarting;

  /// The same when the hub runs inside this phone's app
  ///
  /// In en, this message translates to:
  /// **'Starting on this phone'**
  String get cloudRecordingHubStartingPhone;

  /// Cloud recording page: the hub still doesn't have the paid plan, with a Retry button
  ///
  /// In en, this message translates to:
  /// **'Your hub hasn\'t started'**
  String get cloudRecordingHubLate;

  /// The same when the hub runs inside this phone's app
  ///
  /// In en, this message translates to:
  /// **'This phone hasn\'t started'**
  String get cloudRecordingHubLatePhone;

  /// The bundle covers this camera once the hub is linked to the account
  ///
  /// In en, this message translates to:
  /// **'After you link'**
  String get cloudRecordingAfterLink;

  /// No description provided for @cloudRecordingIncludedHelper.
  ///
  /// In en, this message translates to:
  /// **'No extra charge for this camera'**
  String get cloudRecordingIncludedHelper;

  /// Switch on a camera's cloud recording page: the paid bundle records it, or leaves it out
  ///
  /// In en, this message translates to:
  /// **'Record to cloud'**
  String get cloudRecordingCover;

  /// No description provided for @cloudRecordingCoverKept.
  ///
  /// In en, this message translates to:
  /// **'Event clips kept {count, plural, =1{1 day} other{{count} days}}'**
  String cloudRecordingCoverKept(int count);

  /// No description provided for @cloudRecordingYourPlan.
  ///
  /// In en, this message translates to:
  /// **'Your plan'**
  String get cloudRecordingYourPlan;

  /// No description provided for @cloudRecordingRoundedUp.
  ///
  /// In en, this message translates to:
  /// **'Camera prices added, rounded up'**
  String get cloudRecordingRoundedUp;

  /// No description provided for @cloudRecordingLapseTitle.
  ///
  /// In en, this message translates to:
  /// **'If a plan ends'**
  String get cloudRecordingLapseTitle;

  /// No description provided for @cloudRecordingLapseUploads.
  ///
  /// In en, this message translates to:
  /// **'Uploads stop at once'**
  String get cloudRecordingLapseUploads;

  /// No description provided for @cloudRecordingLapseHub.
  ///
  /// In en, this message translates to:
  /// **'Your hub keeps recording locally'**
  String get cloudRecordingLapseHub;

  /// No description provided for @cloudRecordingLapseClips.
  ///
  /// In en, this message translates to:
  /// **'Cloud clips stay 30 days'**
  String get cloudRecordingLapseClips;

  /// No description provided for @cloudRecordingManage.
  ///
  /// In en, this message translates to:
  /// **'Manage'**
  String get cloudRecordingManage;

  /// No description provided for @cloudRecordingClips.
  ///
  /// In en, this message translates to:
  /// **'Cloud clips'**
  String get cloudRecordingClips;

  /// No description provided for @cloudRecordingStreams.
  ///
  /// In en, this message translates to:
  /// **'Streams'**
  String get cloudRecordingStreams;

  /// No description provided for @cloudRecordingStreamMain.
  ///
  /// In en, this message translates to:
  /// **'HD'**
  String get cloudRecordingStreamMain;

  /// No description provided for @cloudRecordingStreamSub.
  ///
  /// In en, this message translates to:
  /// **'Standard'**
  String get cloudRecordingStreamSub;

  /// No description provided for @cloudRecordingStreamMainHint.
  ///
  /// In en, this message translates to:
  /// **'Full picture, bigger files'**
  String get cloudRecordingStreamMainHint;

  /// No description provided for @cloudRecordingStreamSubHint.
  ///
  /// In en, this message translates to:
  /// **'Smaller files, less detail'**
  String get cloudRecordingStreamSubHint;

  /// No description provided for @cloudRecordingSingleStream.
  ///
  /// In en, this message translates to:
  /// **'This camera sends one stream at a time'**
  String get cloudRecordingSingleStream;

  /// No description provided for @cloudRecordingRecord.
  ///
  /// In en, this message translates to:
  /// **'Record'**
  String get cloudRecordingRecord;

  /// No description provided for @cloudRecordingEvents.
  ///
  /// In en, this message translates to:
  /// **'Events'**
  String get cloudRecordingEvents;

  /// No description provided for @cloudRecordingContinuous.
  ///
  /// In en, this message translates to:
  /// **'24/7'**
  String get cloudRecordingContinuous;

  /// No description provided for @cloudRecordingSchedule.
  ///
  /// In en, this message translates to:
  /// **'Schedule'**
  String get cloudRecordingSchedule;

  /// No description provided for @cloudRecordingKeep.
  ///
  /// In en, this message translates to:
  /// **'Keep for'**
  String get cloudRecordingKeep;

  /// No description provided for @cloudRecordingDays.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 day} other{{count} days}}'**
  String cloudRecordingDays(int count);

  /// No description provided for @cloudRecordingDaysShort.
  ///
  /// In en, this message translates to:
  /// **'{count}d'**
  String cloudRecordingDaysShort(int count);

  /// No description provided for @cloudRecordingWhen.
  ///
  /// In en, this message translates to:
  /// **'When'**
  String get cloudRecordingWhen;

  /// No description provided for @cloudRecordingWhileAway.
  ///
  /// In en, this message translates to:
  /// **'While Away'**
  String get cloudRecordingWhileAway;

  /// No description provided for @cloudRecordingWhileHome.
  ///
  /// In en, this message translates to:
  /// **'While Home'**
  String get cloudRecordingWhileHome;

  /// No description provided for @cloudRecordingHours.
  ///
  /// In en, this message translates to:
  /// **'Hours'**
  String get cloudRecordingHours;

  /// No description provided for @cloudRecordingAllDay.
  ///
  /// In en, this message translates to:
  /// **'All day'**
  String get cloudRecordingAllDay;

  /// No description provided for @cloudRecordingScheduleTitle.
  ///
  /// In en, this message translates to:
  /// **'Record when'**
  String get cloudRecordingScheduleTitle;

  /// No description provided for @cloudRecordingKept.
  ///
  /// In en, this message translates to:
  /// **'{size} kept'**
  String cloudRecordingKept(String size);

  /// No description provided for @cloudRecordingUploaded.
  ///
  /// In en, this message translates to:
  /// **'{size} uploaded a month'**
  String cloudRecordingUploaded(String size);

  /// No description provided for @cloudRecordingEstimated.
  ///
  /// In en, this message translates to:
  /// **'Estimated until real usage is measured'**
  String get cloudRecordingEstimated;

  /// No description provided for @cloudRecordingUploadWarning.
  ///
  /// In en, this message translates to:
  /// **'Needs {rate} of home upload, all day'**
  String cloudRecordingUploadWarning(String rate);

  /// No description provided for @cloudRecordingAllCameras.
  ///
  /// In en, this message translates to:
  /// **'All cameras: {price} a month'**
  String cloudRecordingAllCameras(String price);

  /// No description provided for @cloudRecordingUpFrom.
  ///
  /// In en, this message translates to:
  /// **'Up from {price}'**
  String cloudRecordingUpFrom(String price);

  /// No description provided for @cloudRecordingDownFrom.
  ///
  /// In en, this message translates to:
  /// **'Down from {price}'**
  String cloudRecordingDownFrom(String price);

  /// No description provided for @cloudRecordingTooLarge.
  ///
  /// In en, this message translates to:
  /// **'Too large for one plan'**
  String get cloudRecordingTooLarge;

  /// No description provided for @cloudRecordingTooLargeHelper.
  ///
  /// In en, this message translates to:
  /// **'Keep fewer days or one stream'**
  String get cloudRecordingTooLargeHelper;

  /// No description provided for @cloudRecordingSubscribe.
  ///
  /// In en, this message translates to:
  /// **'Subscribe'**
  String get cloudRecordingSubscribe;

  /// No description provided for @cloudRecordingUpdate.
  ///
  /// In en, this message translates to:
  /// **'Update'**
  String get cloudRecordingUpdate;

  /// No description provided for @cloudRecordingRemove.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get cloudRecordingRemove;

  /// No description provided for @cloudRecordingRemoveTitle.
  ///
  /// In en, this message translates to:
  /// **'Stop cloud recording?'**
  String get cloudRecordingRemoveTitle;

  /// No description provided for @cloudRecordingRemoveHelper.
  ///
  /// In en, this message translates to:
  /// **'Clips already uploaded stay 30 days'**
  String get cloudRecordingRemoveHelper;

  /// No description provided for @cloudRecordingSaved.
  ///
  /// In en, this message translates to:
  /// **'Plan saved'**
  String get cloudRecordingSaved;

  /// No description provided for @cloudRecordingRemoved.
  ///
  /// In en, this message translates to:
  /// **'Plan removed'**
  String get cloudRecordingRemoved;

  /// No description provided for @cloudRecordingPaymentWaiting.
  ///
  /// In en, this message translates to:
  /// **'Saved, waiting for payment'**
  String get cloudRecordingPaymentWaiting;

  /// No description provided for @cloudRecordingNotOwner.
  ///
  /// In en, this message translates to:
  /// **'The link isn\'t ready yet'**
  String get cloudRecordingNotOwner;

  /// No description provided for @cloudRecordingUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Cloud recording isn\'t available'**
  String get cloudRecordingUnavailable;

  /// No description provided for @cloudRecordingEnded.
  ///
  /// In en, this message translates to:
  /// **'Ended, clips until {date}'**
  String cloudRecordingEnded(String date);

  /// No description provided for @cloudRecordingClipsNone.
  ///
  /// In en, this message translates to:
  /// **'No cloud clips yet'**
  String get cloudRecordingClipsNone;

  /// No description provided for @cloudRecordingClipsEmptyDay.
  ///
  /// In en, this message translates to:
  /// **'Nothing uploaded this day'**
  String get cloudRecordingClipsEmptyDay;

  /// No description provided for @cloudRecordingClipsUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Cloud clips unavailable'**
  String get cloudRecordingClipsUnavailable;

  /// No description provided for @cloudRecordingClipsUnavailableHelper.
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach Camstead cloud'**
  String get cloudRecordingClipsUnavailableHelper;

  /// No description provided for @cloudRecordingClipCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 clip} other{{count} clips}}'**
  String cloudRecordingClipCount(int count);

  /// No description provided for @cloudRecordingShare.
  ///
  /// In en, this message translates to:
  /// **'Share'**
  String get cloudRecordingShare;

  /// No description provided for @cloudRecordingKindEvent.
  ///
  /// In en, this message translates to:
  /// **'Event'**
  String get cloudRecordingKindEvent;

  /// No description provided for @cloudRecordingKindContinuous.
  ///
  /// In en, this message translates to:
  /// **'24/7'**
  String get cloudRecordingKindContinuous;

  /// No description provided for @cloudRecordingSelfUploadStream.
  ///
  /// In en, this message translates to:
  /// **'Your camera uploads one stream itself'**
  String get cloudRecordingSelfUploadStream;

  /// No description provided for @cloudRecordingSelfUploadNote.
  ///
  /// In en, this message translates to:
  /// **'Without a hub, clips aren\'t end-to-end encrypted'**
  String get cloudRecordingSelfUploadNote;

  /// No description provided for @cloudRecordingSelfUploading.
  ///
  /// In en, this message translates to:
  /// **'Your camera uploads itself'**
  String get cloudRecordingSelfUploading;

  /// No description provided for @cloudRecordingLapseCard.
  ///
  /// In en, this message translates to:
  /// **'The camera\'s card keeps recording'**
  String get cloudRecordingLapseCard;

  /// No description provided for @cloudRecordingSelfUploadEncrypted.
  ///
  /// In en, this message translates to:
  /// **'Encrypted with your key'**
  String get cloudRecordingSelfUploadEncrypted;

  /// No description provided for @cloudRecordingKeysTitle.
  ///
  /// In en, this message translates to:
  /// **'Your key'**
  String get cloudRecordingKeysTitle;

  /// No description provided for @cloudRecordingKeysEncrypt.
  ///
  /// In en, this message translates to:
  /// **'Encrypt with your key'**
  String get cloudRecordingKeysEncrypt;

  /// No description provided for @cloudRecordingKeysEncryptHelper.
  ///
  /// In en, this message translates to:
  /// **'Sealed on arrival, not end to end'**
  String get cloudRecordingKeysEncryptHelper;

  /// No description provided for @cloudRecordingKeysSave.
  ///
  /// In en, this message translates to:
  /// **'Save key file'**
  String get cloudRecordingKeysSave;

  /// No description provided for @cloudRecordingKeysRotate.
  ///
  /// In en, this message translates to:
  /// **'New key'**
  String get cloudRecordingKeysRotate;

  /// No description provided for @cloudRecordingKeysImport.
  ///
  /// In en, this message translates to:
  /// **'Import key file'**
  String get cloudRecordingKeysImport;

  /// No description provided for @cloudRecordingKeysRestore.
  ///
  /// In en, this message translates to:
  /// **'Restore your keys'**
  String get cloudRecordingKeysRestore;

  /// No description provided for @cloudRecordingKeysRestoreHelper.
  ///
  /// In en, this message translates to:
  /// **'Needs your recovery code'**
  String get cloudRecordingKeysRestoreHelper;

  /// No description provided for @cloudRecordingKeysAnyone.
  ///
  /// In en, this message translates to:
  /// **'Anyone with the key file can open your clips'**
  String get cloudRecordingKeysAnyone;

  /// No description provided for @cloudRecordingKeysSaveTitle.
  ///
  /// In en, this message translates to:
  /// **'Save your key file'**
  String get cloudRecordingKeysSaveTitle;

  /// No description provided for @cloudRecordingKeysSaveAction.
  ///
  /// In en, this message translates to:
  /// **'Save file'**
  String get cloudRecordingKeysSaveAction;

  /// No description provided for @cloudRecordingKeysRotateTitle.
  ///
  /// In en, this message translates to:
  /// **'Make a new key?'**
  String get cloudRecordingKeysRotateTitle;

  /// No description provided for @cloudRecordingKeysRotateHelper.
  ///
  /// In en, this message translates to:
  /// **'New clips use it, older ones still open'**
  String get cloudRecordingKeysRotateHelper;

  /// No description provided for @cloudRecordingKeysImportHelper.
  ///
  /// In en, this message translates to:
  /// **'Choose the file or paste its text'**
  String get cloudRecordingKeysImportHelper;

  /// No description provided for @cloudRecordingKeysImportField.
  ///
  /// In en, this message translates to:
  /// **'Key file text'**
  String get cloudRecordingKeysImportField;

  /// No description provided for @cloudRecordingKeysChoose.
  ///
  /// In en, this message translates to:
  /// **'Choose file'**
  String get cloudRecordingKeysChoose;

  /// No description provided for @cloudRecordingKeysImportAction.
  ///
  /// In en, this message translates to:
  /// **'Import'**
  String get cloudRecordingKeysImportAction;

  /// No description provided for @cloudRecordingKeysCodeTitle.
  ///
  /// In en, this message translates to:
  /// **'Enter your recovery code'**
  String get cloudRecordingKeysCodeTitle;

  /// No description provided for @cloudRecordingKeysCodeAction.
  ///
  /// In en, this message translates to:
  /// **'Unlock'**
  String get cloudRecordingKeysCodeAction;

  /// No description provided for @cloudRecordingKeysCodeHelper.
  ///
  /// In en, this message translates to:
  /// **'Only this code opens your keys on a new device'**
  String get cloudRecordingKeysCodeHelper;

  /// No description provided for @cloudRecordingKeysOn.
  ///
  /// In en, this message translates to:
  /// **'Uploads now sealed with your key'**
  String get cloudRecordingKeysOn;

  /// No description provided for @cloudRecordingKeysOff.
  ///
  /// In en, this message translates to:
  /// **'New clips aren\'t sealed with your key'**
  String get cloudRecordingKeysOff;

  /// No description provided for @cloudRecordingKeysRotated.
  ///
  /// In en, this message translates to:
  /// **'New clips use the new key'**
  String get cloudRecordingKeysRotated;

  /// No description provided for @cloudRecordingKeysImported.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 key added} other{{count} keys added}}'**
  String cloudRecordingKeysImported(int count);

  /// No description provided for @cloudRecordingKeysNothingNew.
  ///
  /// In en, this message translates to:
  /// **'No new keys in that file'**
  String get cloudRecordingKeysNothingNew;

  /// No description provided for @cloudRecordingKeysRestored.
  ///
  /// In en, this message translates to:
  /// **'Your keys are on this device'**
  String get cloudRecordingKeysRestored;

  /// No description provided for @cloudRecordingKeysWrongCode.
  ///
  /// In en, this message translates to:
  /// **'Wrong recovery code'**
  String get cloudRecordingKeysWrongCode;

  /// No description provided for @cloudRecordingKeysBadFile.
  ///
  /// In en, this message translates to:
  /// **'Not a Camstead key file'**
  String get cloudRecordingKeysBadFile;

  /// No description provided for @cloudRecordingKeysNoCopy.
  ///
  /// In en, this message translates to:
  /// **'No keys saved in the cloud'**
  String get cloudRecordingKeysNoCopy;

  /// No description provided for @cloudRecordingNeedsKeyTitle.
  ///
  /// In en, this message translates to:
  /// **'This clip needs your key'**
  String get cloudRecordingNeedsKeyTitle;

  /// No description provided for @cloudRecordingNeedsKeyHelper.
  ///
  /// In en, this message translates to:
  /// **'Use your recovery code or a key file'**
  String get cloudRecordingNeedsKeyHelper;

  /// No description provided for @cloudRecordingNeedsKeyCode.
  ///
  /// In en, this message translates to:
  /// **'Use code'**
  String get cloudRecordingNeedsKeyCode;

  /// No description provided for @cloudRecordingNeedsKeyFile.
  ///
  /// In en, this message translates to:
  /// **'Key file'**
  String get cloudRecordingNeedsKeyFile;

  /// ADR 0061: the sheet's title the first time the owner opens a Ring camera's live view, and the camera settings switch. The camera's video can only come through its maker's cloud. {maker} is the maker's name (Ring)
  ///
  /// In en, this message translates to:
  /// **'Video through {maker}'**
  String cloudVideoTitle(String maker);

  /// Under cloudVideoTitle, in the sheet and under the settings switch: the one plain line about what turning it on means
  ///
  /// In en, this message translates to:
  /// **'Live video goes through {maker}\'s servers'**
  String cloudVideoLine(String maker);

  /// ADR 0082: under the camera settings switch (cloudVideoTitle) of a camera whose video comes from home first (a Wyze camera over TUTK): on, the hub uses the maker's cloud only when the camera doesn't answer at home
  ///
  /// In en, this message translates to:
  /// **'When it doesn\'t answer at home'**
  String get cloudVideoAway;

  /// Button in the first-view sheet: let the hub fetch this camera's video through the maker's cloud
  ///
  /// In en, this message translates to:
  /// **'Turn on'**
  String get cloudVideoTurnOn;

  /// Button in the first-view sheet: keep it off; the app doesn't ask again
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get cloudVideoNotNow;

  /// Over the live view while video through the maker's cloud is off for this camera
  ///
  /// In en, this message translates to:
  /// **'{maker} video is off'**
  String cloudVideoOff(String maker);

  /// Under cloudVideoOff, for the owner or an admin: the camera's settings have the switch
  ///
  /// In en, this message translates to:
  /// **'Turn it on in settings'**
  String get cloudVideoOffHelper;

  /// Under cloudVideoOff, for someone who can't turn it on (a member, viewer or guest)
  ///
  /// In en, this message translates to:
  /// **'The owner can turn it on'**
  String get cloudVideoOffHelperViewer;

  /// Button under cloudVideoOffHelper: opens the camera's settings, where the switch is
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get cloudVideoSettings;

  /// Add camera: the maker's account sign-in form (Ring's email and password)
  ///
  /// In en, this message translates to:
  /// **'Sign in to {maker}'**
  String cloudVideoSignInTitle(String maker);

  /// The Ring account's email field
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get cloudVideoEmail;

  /// Button: sign in to the maker's account
  ///
  /// In en, this message translates to:
  /// **'Sign in'**
  String get cloudVideoSignIn;

  /// While the hub signs in to the maker's account
  ///
  /// In en, this message translates to:
  /// **'Signing in to {maker}'**
  String cloudVideoSigningIn(String maker);

  /// The maker's account sent a one-time code (two-step sign-in): its field
  ///
  /// In en, this message translates to:
  /// **'Enter {maker}\'s code'**
  String cloudVideoCodeTitle(String maker);

  /// Under cloudVideoCodeTitle: where the code went, as the hub says it (maker_code_needed's details.sentTo: the maker's masked phone, ***89; empty for an authenticator app's code, which shows cloudVideoCodeSent)
  ///
  /// In en, this message translates to:
  /// **'{maker} sent a code to {sentTo}'**
  String cloudVideoCodeSentTo(String maker, String sentTo);

  /// Under cloudVideoCodeTitle when the account didn't say how it sent the code
  ///
  /// In en, this message translates to:
  /// **'{maker} sent you a code'**
  String cloudVideoCodeSent(String maker);

  /// The one-time code's field
  ///
  /// In en, this message translates to:
  /// **'Code'**
  String get cloudVideoCode;

  /// Button: send the one-time code
  ///
  /// In en, this message translates to:
  /// **'Verify'**
  String get cloudVideoVerify;

  /// The maker's account refused the one-time code (hub error maker_code_wrong)
  ///
  /// In en, this message translates to:
  /// **'That code didn\'t work'**
  String get cloudVideoCodeWrong;

  /// The maker's account refused the email and password
  ///
  /// In en, this message translates to:
  /// **'Email or password is wrong'**
  String get cloudVideoAuthFailed;

  /// Sign-in form: the email field is empty
  ///
  /// In en, this message translates to:
  /// **'Enter your email'**
  String get cloudVideoEmailMissing;

  /// Sign-in form: the password field is empty
  ///
  /// In en, this message translates to:
  /// **'Enter your password'**
  String get cloudVideoPasswordMissing;

  /// The maker revoked the hub's sign-in: on the camera's picture and as the camera settings row that signs in again
  ///
  /// In en, this message translates to:
  /// **'Sign in to {maker} again'**
  String cloudVideoSignInAgain(String maker);

  /// Toast after signing in to the maker's account again: its cameras come back
  ///
  /// In en, this message translates to:
  /// **'Signed in'**
  String get cloudVideoSignedIn;

  /// ADR 0065: under the Arlo sign-in's title: a base station's cameras can also be added locally through HomeKit (the Arlo brand's other line), without Arlo's cloud
  ///
  /// In en, this message translates to:
  /// **'Works without Arlo\'s cloud through HomeKit'**
  String get cloudVideoArloHomekit;

  /// ADR 0065: helper under the password field for makers whose sign-in lasts two hours with no refresh (Arlo): the hub keeps the password to sign in again by itself, and sends it nowhere else
  ///
  /// In en, this message translates to:
  /// **'Kept on your hub, sent only to {maker}'**
  String cloudVideoPasswordKept(String maker);

  /// ADR 0066: the one line under the first-view sheet's line for a Blink camera: live view needs no Blink subscription, and Blink ends each view after about 5 minutes (the hub starts the next, with a short gap)
  ///
  /// In en, this message translates to:
  /// **'No Blink plan needed; 5 minutes a view'**
  String get cloudVideoBlinkNote;

  /// cloudVideoPasswordKept in Phone only, where the hub is this phone
  ///
  /// In en, this message translates to:
  /// **'Kept on this phone, sent only to {maker}'**
  String cloudVideoPasswordKeptPhone(String maker);

  /// No description provided for @codecTitle.
  ///
  /// In en, this message translates to:
  /// **'Video format'**
  String get codecTitle;

  /// No description provided for @codecH265Hint.
  ///
  /// In en, this message translates to:
  /// **'This camera sends H.265'**
  String get codecH265Hint;

  /// No description provided for @codecSwitchTitle.
  ///
  /// In en, this message translates to:
  /// **'Switch to H.264?'**
  String get codecSwitchTitle;

  /// No description provided for @codecSwitchHelper.
  ///
  /// In en, this message translates to:
  /// **'Every device plays H.264.'**
  String get codecSwitchHelper;

  /// No description provided for @codecSwitch.
  ///
  /// In en, this message translates to:
  /// **'Switch'**
  String get codecSwitch;

  /// No description provided for @codecSwitched.
  ///
  /// In en, this message translates to:
  /// **'Now H.264'**
  String get codecSwitched;

  /// No description provided for @errorOfflinePhone.
  ///
  /// In en, this message translates to:
  /// **'Camstead couldn\'t start. Reopen it.'**
  String get errorOfflinePhone;

  /// No description provided for @errorDiskFullPhone.
  ///
  /// In en, this message translates to:
  /// **'This phone is full'**
  String get errorDiskFullPhone;

  /// No description provided for @offlineTitlePhone.
  ///
  /// In en, this message translates to:
  /// **'Starting again'**
  String get offlineTitlePhone;

  /// No description provided for @appName.
  ///
  /// In en, this message translates to:
  /// **'Camstead'**
  String get appName;

  /// No description provided for @navCameras.
  ///
  /// In en, this message translates to:
  /// **'Cameras'**
  String get navCameras;

  /// No description provided for @navHistory.
  ///
  /// In en, this message translates to:
  /// **'History'**
  String get navHistory;

  /// No description provided for @navSettings.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get navSettings;

  /// No description provided for @commonRetry.
  ///
  /// In en, this message translates to:
  /// **'Retry'**
  String get commonRetry;

  /// Opens the phone's own settings, on this app's page
  ///
  /// In en, this message translates to:
  /// **'Open settings'**
  String get commonOpenSettings;

  /// No description provided for @commonCancel.
  ///
  /// In en, this message translates to:
  /// **'Cancel'**
  String get commonCancel;

  /// No description provided for @commonDone.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get commonDone;

  /// No description provided for @commonSave.
  ///
  /// In en, this message translates to:
  /// **'Save'**
  String get commonSave;

  /// No description provided for @commonContinue.
  ///
  /// In en, this message translates to:
  /// **'Continue'**
  String get commonContinue;

  /// No description provided for @commonRemove.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get commonRemove;

  /// No description provided for @commonBack.
  ///
  /// In en, this message translates to:
  /// **'Back'**
  String get commonBack;

  /// No description provided for @commonClose.
  ///
  /// In en, this message translates to:
  /// **'Close'**
  String get commonClose;

  /// No description provided for @commonShare.
  ///
  /// In en, this message translates to:
  /// **'Share'**
  String get commonShare;

  /// ADR 0109: on a computer, in place of Share for a link
  ///
  /// In en, this message translates to:
  /// **'Copy link'**
  String get commonCopyLink;

  /// No description provided for @commonLinkCopied.
  ///
  /// In en, this message translates to:
  /// **'Link copied'**
  String get commonLinkCopied;

  /// No description provided for @commonRename.
  ///
  /// In en, this message translates to:
  /// **'Rename'**
  String get commonRename;

  /// No description provided for @commonName.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get commonName;

  /// No description provided for @commonOwner.
  ///
  /// In en, this message translates to:
  /// **'Owner'**
  String get commonOwner;

  /// No description provided for @commonMember.
  ///
  /// In en, this message translates to:
  /// **'Member'**
  String get commonMember;

  /// No description provided for @commonThisPhone.
  ///
  /// In en, this message translates to:
  /// **'This phone'**
  String get commonThisPhone;

  /// ADR 0109: the device the app runs on, a phone or a computer (the account's signed-in list)
  ///
  /// In en, this message translates to:
  /// **'This device'**
  String get commonThisDevice;

  /// Under Phone only on Welcome and atop Settings → Hub: the hub built into the app doesn't load on this phone (no library for its processor).
  ///
  /// In en, this message translates to:
  /// **'This phone can\'t run the hub'**
  String get commonPhoneCantRunHub;

  /// No description provided for @commonDemo.
  ///
  /// In en, this message translates to:
  /// **'Demo'**
  String get commonDemo;

  /// A range of times or days: "8:00 to 17:00", "Mon to Fri"
  ///
  /// In en, this message translates to:
  /// **'{start} to {end}'**
  String commonRange(String start, String end);

  /// What a screen reader says for a spinner with no words beside it
  ///
  /// In en, this message translates to:
  /// **'Loading'**
  String get commonLoading;

  /// A value the camera or hub has none for
  ///
  /// In en, this message translates to:
  /// **'Not set'**
  String get commonNotSet;

  /// No description provided for @errorOffline.
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach your hub'**
  String get errorOffline;

  /// No description provided for @errorUnauthorized.
  ///
  /// In en, this message translates to:
  /// **'This device was removed'**
  String get errorUnauthorized;

  /// No description provided for @errorForbidden.
  ///
  /// In en, this message translates to:
  /// **'Your role can\'t do that'**
  String get errorForbidden;

  /// No description provided for @errorOutsideHours.
  ///
  /// In en, this message translates to:
  /// **'Outside your hours'**
  String get errorOutsideHours;

  /// No description provided for @errorRelayLimit.
  ///
  /// In en, this message translates to:
  /// **'Relay limit reached'**
  String get errorRelayLimit;

  /// No description provided for @errorNotFound.
  ///
  /// In en, this message translates to:
  /// **'It\'s gone'**
  String get errorNotFound;

  /// No description provided for @errorInvalid.
  ///
  /// In en, this message translates to:
  /// **'That didn\'t work'**
  String get errorInvalid;

  /// No description provided for @errorPairingCode.
  ///
  /// In en, this message translates to:
  /// **'Code expired. Get a new one'**
  String get errorPairingCode;

  /// No description provided for @errorCameraOffline.
  ///
  /// In en, this message translates to:
  /// **'Camera is offline'**
  String get errorCameraOffline;

  /// No description provided for @errorCameraAuth.
  ///
  /// In en, this message translates to:
  /// **'Wrong camera password'**
  String get errorCameraAuth;

  /// No description provided for @errorUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This camera can\'t do that'**
  String get errorUnsupported;

  /// No description provided for @errorRateLimited.
  ///
  /// In en, this message translates to:
  /// **'Too many tries. Wait a bit'**
  String get errorRateLimited;

  /// No description provided for @errorClipRecording.
  ///
  /// In en, this message translates to:
  /// **'Still recording. Try soon'**
  String get errorClipRecording;

  /// No description provided for @errorPinMismatch.
  ///
  /// In en, this message translates to:
  /// **'Hub identity doesn\'t match'**
  String get errorPinMismatch;

  /// No description provided for @errorInvalidLink.
  ///
  /// In en, this message translates to:
  /// **'Not a Camstead code'**
  String get errorInvalidLink;

  /// No description provided for @errorHubMismatch.
  ///
  /// In en, this message translates to:
  /// **'That\'s a different hub'**
  String get errorHubMismatch;

  /// No description provided for @errorGeneric.
  ///
  /// In en, this message translates to:
  /// **'Something went wrong'**
  String get errorGeneric;

  /// No description provided for @errorDiskFull.
  ///
  /// In en, this message translates to:
  /// **'The hub\'s disk is full'**
  String get errorDiskFull;

  /// No description provided for @errorHubRemoved.
  ///
  /// In en, this message translates to:
  /// **'{hub} removed this device'**
  String errorHubRemoved(String hub);

  /// No description provided for @offlineTitle.
  ///
  /// In en, this message translates to:
  /// **'Hub out of reach'**
  String get offlineTitle;

  /// No description provided for @offlineHelper.
  ///
  /// In en, this message translates to:
  /// **'Showing the last pictures'**
  String get offlineHelper;

  /// Button on the offline state shown when the hub doesn't answer and this phone kept nothing to show (ADR 0120)
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get offlineTryAgain;

  /// Toast: a hub setting tapped while the hub can't be reached (Settings → Hub → Away from home)
  ///
  /// In en, this message translates to:
  /// **'Change this on your home Wi-Fi'**
  String get offlineChangeAtHome;

  /// Status line over a screen showing this phone's copy of the hub's data while the hub doesn't answer (ADR 0120)
  ///
  /// In en, this message translates to:
  /// **'Offline · updated just now'**
  String get offlineUpdatedJustNow;

  /// No description provided for @offlineUpdatedMinutes.
  ///
  /// In en, this message translates to:
  /// **'Offline · updated {n} min ago'**
  String offlineUpdatedMinutes(int n);

  /// No description provided for @offlineUpdatedHours.
  ///
  /// In en, this message translates to:
  /// **'Offline · updated {n} h ago'**
  String offlineUpdatedHours(int n);

  /// {when} is a time today (8:15 PM) or a date (Oct 3)
  ///
  /// In en, this message translates to:
  /// **'Offline · updated {when}'**
  String offlineUpdatedOn(String when);

  /// No description provided for @linkOnline.
  ///
  /// In en, this message translates to:
  /// **'Live'**
  String get linkOnline;

  /// No description provided for @linkConnecting.
  ///
  /// In en, this message translates to:
  /// **'Connecting'**
  String get linkConnecting;

  /// No description provided for @linkOffline.
  ///
  /// In en, this message translates to:
  /// **'Offline'**
  String get linkOffline;

  /// Short connection status (ADR 0121): the phone reaches the hub on the home network. Settings → Hub row value, Cameras header pill
  ///
  /// In en, this message translates to:
  /// **'At home'**
  String get linkHome;

  /// Short connection status: reached through the owner's VPN
  ///
  /// In en, this message translates to:
  /// **'VPN'**
  String get linkVpn;

  /// Short connection status: reached away from home through the helper (the cloud route)
  ///
  /// In en, this message translates to:
  /// **'Away'**
  String get linkAway;

  /// Short connection status: the hub doesn't answer
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach'**
  String get linkCantReach;

  /// Short connection status: the hub removed this phone
  ///
  /// In en, this message translates to:
  /// **'Signed out'**
  String get linkSignedOut;

  /// Connection status headline (Settings → Hub top row, status sheet), ≤ 5 words
  ///
  /// In en, this message translates to:
  /// **'Connected at home'**
  String get linkHomeTitle;

  /// No description provided for @linkVpnTitle.
  ///
  /// In en, this message translates to:
  /// **'Connected through VPN'**
  String get linkVpnTitle;

  /// No description provided for @linkAwayTitle.
  ///
  /// In en, this message translates to:
  /// **'Connected away from home'**
  String get linkAwayTitle;

  /// No description provided for @linkConnectingTitle.
  ///
  /// In en, this message translates to:
  /// **'Connecting to hub'**
  String get linkConnectingTitle;

  /// No description provided for @linkCantReachTitle.
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach hub'**
  String get linkCantReachTitle;

  /// No description provided for @linkSignedOutTitle.
  ///
  /// In en, this message translates to:
  /// **'Signed out of hub'**
  String get linkSignedOutTitle;

  /// One line under the connection status: how or why. ≤ 1 line
  ///
  /// In en, this message translates to:
  /// **'On your home network'**
  String get linkWhyHome;

  /// No description provided for @linkWhyVpn.
  ///
  /// In en, this message translates to:
  /// **'Through your private network'**
  String get linkWhyVpn;

  /// No description provided for @linkWhyAway.
  ///
  /// In en, this message translates to:
  /// **'Through the internet, not your Wi-Fi'**
  String get linkWhyAway;

  /// No description provided for @linkWhyConnecting.
  ///
  /// In en, this message translates to:
  /// **'Finding your hub'**
  String get linkWhyConnecting;

  /// No description provided for @linkWhyPhoneOffline.
  ///
  /// In en, this message translates to:
  /// **'This phone is offline'**
  String get linkWhyPhoneOffline;

  /// No description provided for @linkWhyHomeOnly.
  ///
  /// In en, this message translates to:
  /// **'Your hub is set to Home only'**
  String get linkWhyHomeOnly;

  /// No description provided for @linkWhyHubOff.
  ///
  /// In en, this message translates to:
  /// **'Your hub may be off or offline'**
  String get linkWhyHubOff;

  /// No description provided for @linkWhySignedOut.
  ///
  /// In en, this message translates to:
  /// **'Your hub removed this phone'**
  String get linkWhySignedOut;

  /// What to do, one line under the reason in the connection status sheet
  ///
  /// In en, this message translates to:
  /// **'Check Wi-Fi or mobile data'**
  String get linkTipPhoneOffline;

  /// No description provided for @linkTipHubOff.
  ///
  /// In en, this message translates to:
  /// **'Check the hub has power and internet'**
  String get linkTipHubOff;

  /// No description provided for @linkTipSignedOut.
  ///
  /// In en, this message translates to:
  /// **'Pair this phone again'**
  String get linkTipSignedOut;

  /// When the hub last answered, under "Can't reach hub"
  ///
  /// In en, this message translates to:
  /// **'Last seen just now'**
  String get linkSeenJustNow;

  /// No description provided for @linkSeenMinutes.
  ///
  /// In en, this message translates to:
  /// **'Last seen {n} min ago'**
  String linkSeenMinutes(int n);

  /// No description provided for @linkSeenHours.
  ///
  /// In en, this message translates to:
  /// **'Last seen {n} h ago'**
  String linkSeenHours(int n);

  /// {when} is a time today (8:15 PM) or a date (Oct 3)
  ///
  /// In en, this message translates to:
  /// **'Last seen {when}'**
  String linkSeenOn(String when);

  /// Under a setting that only works while the hub answers, shown dimmed instead of hidden (ADR 0121)
  ///
  /// In en, this message translates to:
  /// **'Needs the hub'**
  String get linkNeedsHub;

  /// No description provided for @timeJustNow.
  ///
  /// In en, this message translates to:
  /// **'Just now'**
  String get timeJustNow;

  /// No description provided for @timeMinutesAgo.
  ///
  /// In en, this message translates to:
  /// **'{n} min ago'**
  String timeMinutesAgo(int n);

  /// No description provided for @timeHoursAgo.
  ///
  /// In en, this message translates to:
  /// **'{n} h ago'**
  String timeHoursAgo(int n);

  /// No description provided for @timeToday.
  ///
  /// In en, this message translates to:
  /// **'Today'**
  String get timeToday;

  /// No description provided for @timeYesterday.
  ///
  /// In en, this message translates to:
  /// **'Yesterday'**
  String get timeYesterday;

  /// No description provided for @timeSeconds.
  ///
  /// In en, this message translates to:
  /// **'{n} s'**
  String timeSeconds(int n);

  /// No description provided for @timeMinutes.
  ///
  /// In en, this message translates to:
  /// **'{m} min {s} s'**
  String timeMinutes(int m, int s);

  /// No description provided for @timeOngoing.
  ///
  /// In en, this message translates to:
  /// **'Now'**
  String get timeOngoing;

  /// No description provided for @kindMotion.
  ///
  /// In en, this message translates to:
  /// **'Motion'**
  String get kindMotion;

  /// No description provided for @kindPerson.
  ///
  /// In en, this message translates to:
  /// **'Person'**
  String get kindPerson;

  /// No description provided for @kindPeople.
  ///
  /// In en, this message translates to:
  /// **'People'**
  String get kindPeople;

  /// No description provided for @kindPet.
  ///
  /// In en, this message translates to:
  /// **'Pet'**
  String get kindPet;

  /// No description provided for @kindPets.
  ///
  /// In en, this message translates to:
  /// **'Pets'**
  String get kindPets;

  /// No description provided for @kindVehicle.
  ///
  /// In en, this message translates to:
  /// **'Vehicle'**
  String get kindVehicle;

  /// No description provided for @kindVehicles.
  ///
  /// In en, this message translates to:
  /// **'Vehicles'**
  String get kindVehicles;

  /// No description provided for @kindVisitor.
  ///
  /// In en, this message translates to:
  /// **'Visitor'**
  String get kindVisitor;

  /// No description provided for @kindCry.
  ///
  /// In en, this message translates to:
  /// **'Crying'**
  String get kindCry;

  /// No description provided for @kindSound.
  ///
  /// In en, this message translates to:
  /// **'Loud sound'**
  String get kindSound;

  /// No description provided for @kindSounds.
  ///
  /// In en, this message translates to:
  /// **'Sounds'**
  String get kindSounds;

  /// No description provided for @kindBicycle.
  ///
  /// In en, this message translates to:
  /// **'Bicycle'**
  String get kindBicycle;

  /// No description provided for @kindCar.
  ///
  /// In en, this message translates to:
  /// **'Car'**
  String get kindCar;

  /// No description provided for @kindMotorcycle.
  ///
  /// In en, this message translates to:
  /// **'Motorcycle'**
  String get kindMotorcycle;

  /// No description provided for @kindBus.
  ///
  /// In en, this message translates to:
  /// **'Bus'**
  String get kindBus;

  /// No description provided for @kindTruck.
  ///
  /// In en, this message translates to:
  /// **'Truck'**
  String get kindTruck;

  /// No description provided for @kindBird.
  ///
  /// In en, this message translates to:
  /// **'Bird'**
  String get kindBird;

  /// No description provided for @kindCat.
  ///
  /// In en, this message translates to:
  /// **'Cat'**
  String get kindCat;

  /// No description provided for @kindDog.
  ///
  /// In en, this message translates to:
  /// **'Dog'**
  String get kindDog;

  /// No description provided for @kindHorse.
  ///
  /// In en, this message translates to:
  /// **'Horse'**
  String get kindHorse;

  /// No description provided for @kindSheep.
  ///
  /// In en, this message translates to:
  /// **'Sheep'**
  String get kindSheep;

  /// No description provided for @kindCow.
  ///
  /// In en, this message translates to:
  /// **'Cow'**
  String get kindCow;

  /// No description provided for @kindBear.
  ///
  /// In en, this message translates to:
  /// **'Bear'**
  String get kindBear;

  /// No description provided for @modeHome.
  ///
  /// In en, this message translates to:
  /// **'Home'**
  String get modeHome;

  /// No description provided for @modeAway.
  ///
  /// In en, this message translates to:
  /// **'Away'**
  String get modeAway;

  /// Cameras home: the Home card's title (alerts off while home)
  ///
  /// In en, this message translates to:
  /// **'I\'m home'**
  String get modeHomeCard;

  /// Cameras home: the Away card's title (alerts on)
  ///
  /// In en, this message translates to:
  /// **'I\'m away'**
  String get modeAwayCard;

  /// No description provided for @modeHomeHelper.
  ///
  /// In en, this message translates to:
  /// **'Alerts off'**
  String get modeHomeHelper;

  /// No description provided for @modeAwayHelper.
  ///
  /// In en, this message translates to:
  /// **'Alerts on'**
  String get modeAwayHelper;

  /// No description provided for @devMenuTitle.
  ///
  /// In en, this message translates to:
  /// **'Dev menu'**
  String get devMenuTitle;

  /// No description provided for @devGallery.
  ///
  /// In en, this message translates to:
  /// **'Components'**
  String get devGallery;

  /// No description provided for @devThemes.
  ///
  /// In en, this message translates to:
  /// **'Theme check'**
  String get devThemes;

  /// No description provided for @devDemoMode.
  ///
  /// In en, this message translates to:
  /// **'Demo mode'**
  String get devDemoMode;

  /// No description provided for @devReset.
  ///
  /// In en, this message translates to:
  /// **'Reset app'**
  String get devReset;

  /// No description provided for @devResetDone.
  ///
  /// In en, this message translates to:
  /// **'App reset'**
  String get devResetDone;

  /// No description provided for @galleryButtons.
  ///
  /// In en, this message translates to:
  /// **'Buttons'**
  String get galleryButtons;

  /// No description provided for @galleryChips.
  ///
  /// In en, this message translates to:
  /// **'Chips'**
  String get galleryChips;

  /// No description provided for @gallerySegmented.
  ///
  /// In en, this message translates to:
  /// **'Segmented'**
  String get gallerySegmented;

  /// No description provided for @galleryBadges.
  ///
  /// In en, this message translates to:
  /// **'Badges'**
  String get galleryBadges;

  /// No description provided for @galleryCards.
  ///
  /// In en, this message translates to:
  /// **'Cards and rows'**
  String get galleryCards;

  /// No description provided for @gallerySkeleton.
  ///
  /// In en, this message translates to:
  /// **'Loading'**
  String get gallerySkeleton;

  /// No description provided for @galleryToasts.
  ///
  /// In en, this message translates to:
  /// **'Toasts'**
  String get galleryToasts;

  /// No description provided for @galleryHold.
  ///
  /// In en, this message translates to:
  /// **'Hold to confirm'**
  String get galleryHold;

  /// No description provided for @galleryEmpty.
  ///
  /// In en, this message translates to:
  /// **'Empty state'**
  String get galleryEmpty;

  /// No description provided for @galleryLoading.
  ///
  /// In en, this message translates to:
  /// **'Loading'**
  String get galleryLoading;

  /// No description provided for @galleryPrimary.
  ///
  /// In en, this message translates to:
  /// **'Primary'**
  String get galleryPrimary;

  /// No description provided for @gallerySecondary.
  ///
  /// In en, this message translates to:
  /// **'Secondary'**
  String get gallerySecondary;

  /// No description provided for @galleryGhost.
  ///
  /// In en, this message translates to:
  /// **'Ghost'**
  String get galleryGhost;

  /// No description provided for @galleryDestructive.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get galleryDestructive;

  /// No description provided for @galleryToastInfo.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get galleryToastInfo;

  /// No description provided for @galleryToastError.
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach hub'**
  String get galleryToastError;

  /// No description provided for @galleryToastSuccess.
  ///
  /// In en, this message translates to:
  /// **'Camera added'**
  String get galleryToastSuccess;

  /// No description provided for @errorMicrophonePermission.
  ///
  /// In en, this message translates to:
  /// **'Allow microphone access'**
  String get errorMicrophonePermission;

  /// No description provided for @errorMicrophoneUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Microphone unavailable'**
  String get errorMicrophoneUnavailable;

  /// No description provided for @errorTalkBusy.
  ///
  /// In en, this message translates to:
  /// **'Someone else is talking'**
  String get errorTalkBusy;

  /// No description provided for @errorTalkEnded.
  ///
  /// In en, this message translates to:
  /// **'Talk session ended'**
  String get errorTalkEnded;

  /// No description provided for @errorPrivacy.
  ///
  /// In en, this message translates to:
  /// **'Privacy mode is on'**
  String get errorPrivacy;

  /// No description provided for @errorPrivacyUnchanged.
  ///
  /// In en, this message translates to:
  /// **'Camera didn\'t switch'**
  String get errorPrivacyUnchanged;

  /// No description provided for @errorClaimed.
  ///
  /// In en, this message translates to:
  /// **'Belongs to another home'**
  String get errorClaimed;

  /// No description provided for @errorNotReset.
  ///
  /// In en, this message translates to:
  /// **'Camera not reset'**
  String get errorNotReset;

  /// No description provided for @errorNotHome.
  ///
  /// In en, this message translates to:
  /// **'Connect to home Wi-Fi'**
  String get errorNotHome;

  /// No description provided for @errorRejoinRefused.
  ///
  /// In en, this message translates to:
  /// **'The hub said no'**
  String get errorRejoinRefused;

  /// No description provided for @errorPlanRequired.
  ///
  /// In en, this message translates to:
  /// **'Needs Plus'**
  String get errorPlanRequired;

  /// No description provided for @errorNotLinked.
  ///
  /// In en, this message translates to:
  /// **'Hub isn\'t linked'**
  String get errorNotLinked;

  /// No description provided for @errorBadBackup.
  ///
  /// In en, this message translates to:
  /// **'Wrong recovery code'**
  String get errorBadBackup;

  /// No description provided for @errorNeedsKey.
  ///
  /// In en, this message translates to:
  /// **'This clip needs your key'**
  String get errorNeedsKey;

  /// No description provided for @errorNotFresh.
  ///
  /// In en, this message translates to:
  /// **'Only on a new hub'**
  String get errorNotFresh;

  /// No description provided for @errorCloudUnreachable.
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach Camstead cloud'**
  String get errorCloudUnreachable;

  /// No description provided for @errorLocked.
  ///
  /// In en, this message translates to:
  /// **'Set on the hub'**
  String get errorLocked;

  /// History → Day: the camera's card didn't answer (busy); it's read again on its own
  ///
  /// In en, this message translates to:
  /// **'Card busy, retrying…'**
  String get dayBarBusy;

  /// History → Day: button, the day's videos as a list
  ///
  /// In en, this message translates to:
  /// **'Show list'**
  String get dayBarList;

  /// No description provided for @dayBarListTitle.
  ///
  /// In en, this message translates to:
  /// **'The day\'s video'**
  String get dayBarListTitle;

  /// A run of around-the-clock video on the hub (or this phone)
  ///
  /// In en, this message translates to:
  /// **'24/7 video'**
  String get dayBarRun;

  /// No description provided for @dayBarCardItem.
  ///
  /// In en, this message translates to:
  /// **'Card recording'**
  String get dayBarCardItem;

  /// No description provided for @dayBarCloudItem.
  ///
  /// In en, this message translates to:
  /// **'Cloud clip'**
  String get dayBarCloudItem;

  /// How long a long video is: hours and minutes
  ///
  /// In en, this message translates to:
  /// **'{h} h {m} min'**
  String dayBarHours(int h, int m);

  /// Screen reader label of one video on the day: what it is, when it starts, how long it is
  ///
  /// In en, this message translates to:
  /// **'{what}, {at}, {length}'**
  String dayBarItem(String what, String at, String length);

  /// ADR 0109: the Mac's app menu item that opens Settings (⌘,), with the ellipsis macOS menus use
  ///
  /// In en, this message translates to:
  /// **'Settings…'**
  String get desktopMenuSettings;

  /// ADR 0109: the Mac's Window menu
  ///
  /// In en, this message translates to:
  /// **'Window'**
  String get desktopMenuWindow;

  /// The Mac's Edit menu (macOS's own word)
  ///
  /// In en, this message translates to:
  /// **'Edit'**
  String get desktopMenuEdit;

  /// The Mac's Edit menu item (⌘Z)
  ///
  /// In en, this message translates to:
  /// **'Undo'**
  String get desktopMenuUndo;

  /// The Mac's Edit menu item (⇧⌘Z)
  ///
  /// In en, this message translates to:
  /// **'Redo'**
  String get desktopMenuRedo;

  /// The Mac's Edit menu item (⌘X)
  ///
  /// In en, this message translates to:
  /// **'Cut'**
  String get desktopMenuCut;

  /// The Mac's Edit menu item (⌘C)
  ///
  /// In en, this message translates to:
  /// **'Copy'**
  String get desktopMenuCopy;

  /// The Mac's Edit menu item (⌘V): a pair link, a camera's address
  ///
  /// In en, this message translates to:
  /// **'Paste'**
  String get desktopMenuPaste;

  /// The Mac's Edit menu item (⌘A), macOS's own capitals
  ///
  /// In en, this message translates to:
  /// **'Select All'**
  String get desktopMenuSelectAll;

  /// The Mac's Window menu item (⌘W): closes the window (while the Mac is the hub it hides, the hub keeps running)
  ///
  /// In en, this message translates to:
  /// **'Close'**
  String get desktopMenuClose;

  /// ADR 0109, Linux: the default action of an alert (opens the event)
  ///
  /// In en, this message translates to:
  /// **'Open'**
  String get desktopOpen;

  /// ADR 0109, Linux: headline when no Secret Service (GNOME Keyring, KWallet) answers, so the app can't keep its keys
  ///
  /// In en, this message translates to:
  /// **'Keyring needed'**
  String get desktopKeyringTitle;

  /// One line under desktopKeyringTitle
  ///
  /// In en, this message translates to:
  /// **'Camstead keeps its keys in your keyring'**
  String get desktopKeyringHelper;

  /// The footnote under the Try again button on the keyring page
  ///
  /// In en, this message translates to:
  /// **'Start GNOME Keyring or KWallet, then try again'**
  String get desktopKeyringFootnote;

  /// ADR 0109, the desktop hub: Welcome's button (2 words at most) on a computer, in place of Phone only. The hub inside the app starts, this app pairs with it as owner, and it becomes the home's hub (tray, login)
  ///
  /// In en, this message translates to:
  /// **'This computer'**
  String get desktopHubUseThis;

  /// One line under desktopHubUseThis on Welcome
  ///
  /// In en, this message translates to:
  /// **'No hub? This computer runs your cameras.'**
  String get desktopHubUseThisHelper;

  /// Toast when the hub inside the app didn't start or pair on a computer
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t start on this computer'**
  String get desktopHubFailed;

  /// Under This computer on Welcome and atop Settings → Hub: this build has no hub library for this computer
  ///
  /// In en, this message translates to:
  /// **'This computer can\'t run the hub'**
  String get desktopHubCantRun;

  /// Linux with no Secret Service: the hub inside the app can't keep the key that seals its camera passwords (one line)
  ///
  /// In en, this message translates to:
  /// **'The hub needs your keyring'**
  String get desktopHubNeedsKeyring;

  /// Sheet headline: another Camstead hub (camstead-hub, the download) already answers on this computer, so the app pairs with it instead of starting its own
  ///
  /// In en, this message translates to:
  /// **'A hub runs here'**
  String get desktopHubFoundTitle;

  /// One line under desktopHubFoundTitle; name is that hub's name
  ///
  /// In en, this message translates to:
  /// **'{name} already runs on this computer'**
  String desktopHubFoundHelper(String name);

  /// Set up a hub on a computer: this computer becomes the hub (row title)
  ///
  /// In en, this message translates to:
  /// **'Use this computer'**
  String get desktopHubSetUpThis;

  /// One line under desktopHubSetUpThis
  ///
  /// In en, this message translates to:
  /// **'Kept on at home, as the hub'**
  String get desktopHubSetUpThisHelper;

  /// Set up a hub on a computer: the hub on another computer (mycamstead.com's hub page), in place of On a computer
  ///
  /// In en, this message translates to:
  /// **'Another computer'**
  String get desktopHubAnotherComputer;

  /// Settings: the hub inside the app on a computer with Use as hub off (as This phone on a phone)
  ///
  /// In en, this message translates to:
  /// **'This computer'**
  String get desktopHubThisComputer;

  /// No description provided for @desktopHubTurnOnTitle.
  ///
  /// In en, this message translates to:
  /// **'Make this computer the hub?'**
  String get desktopHubTurnOnTitle;

  /// No description provided for @desktopHubTurnOnHelper.
  ///
  /// In en, this message translates to:
  /// **'Keep it on at home.'**
  String get desktopHubTurnOnHelper;

  /// No description provided for @desktopHubDone.
  ///
  /// In en, this message translates to:
  /// **'This computer is the hub'**
  String get desktopHubDone;

  /// Settings → Hub on a computer that is the hub
  ///
  /// In en, this message translates to:
  /// **'Keep this computer on and at home.'**
  String get desktopHubFootnote;

  /// No description provided for @desktopHubForgetTitle.
  ///
  /// In en, this message translates to:
  /// **'Remove computer setup?'**
  String get desktopHubForgetTitle;

  /// No description provided for @desktopHubForgetHelper.
  ///
  /// In en, this message translates to:
  /// **'Deletes this computer\'s cameras, passwords and clips'**
  String get desktopHubForgetHelper;

  /// Settings → Hub on a computer that is the hub: the app opens hidden when the computer starts, so the hub runs again
  ///
  /// In en, this message translates to:
  /// **'Open at login'**
  String get desktopHubOpenAtLogin;

  /// Open at login's value when macOS's Login Items or Windows' Startup apps hold it back; a tap opens that page
  ///
  /// In en, this message translates to:
  /// **'Needs approval'**
  String get desktopHubNeedsApproval;

  /// Open at login's value where the computer has none (macOS before 13)
  ///
  /// In en, this message translates to:
  /// **'Unavailable'**
  String get desktopHubUnavailable;

  /// Settings → Hub on a computer that is the hub: a switch that stops the computer sleeping while it is the hub
  ///
  /// In en, this message translates to:
  /// **'Keep awake'**
  String get desktopHubKeepAwake;

  /// Keep awake's line while its switch is on
  ///
  /// In en, this message translates to:
  /// **'This computer won\'t sleep'**
  String get desktopHubKeepAwakeHelper;

  /// Keep awake's line while its switch is off
  ///
  /// In en, this message translates to:
  /// **'This computer can sleep'**
  String get desktopHubKeepAwakeOffHelper;

  /// Settings → Hub, Linux: the desktop shows no tray (GNOME without the AppIndicator extension); the window still hides when closed
  ///
  /// In en, this message translates to:
  /// **'No tray icon on this desktop'**
  String get desktopHubNoTray;

  /// Settings → Hub on Windows: whether phones at home may reach the hub through Windows Firewall; a tap asks again
  ///
  /// In en, this message translates to:
  /// **'Firewall'**
  String get desktopHubFirewall;

  /// No description provided for @desktopHubFirewallAllowed.
  ///
  /// In en, this message translates to:
  /// **'Allowed'**
  String get desktopHubFirewallAllowed;

  /// No description provided for @desktopHubFirewallBlocked.
  ///
  /// In en, this message translates to:
  /// **'Not allowed'**
  String get desktopHubFirewallBlocked;

  /// Settings → Hub on Windows, under Firewall: the hub's rules are for Private networks only, so phones can't reach it while Windows has the home Wi-Fi as Public (Settings → Network → Wi-Fi → Private network)
  ///
  /// In en, this message translates to:
  /// **'Only on a Private network'**
  String get desktopHubFirewallPrivate;

  /// The tray menu's item and Settings → Hub's row on a computer that is the hub: shows the QR another phone scans (it then asks to join, ADR 0107). The QR is for phones: computers paste the link
  ///
  /// In en, this message translates to:
  /// **'Pair a phone'**
  String get desktopHubPairPhone;

  /// One line above the QR on Pair a phone
  ///
  /// In en, this message translates to:
  /// **'Scan it with the Camstead app'**
  String get desktopHubPairScan;

  /// One line under the QR: whoever scans it asks to join, the owner approves
  ///
  /// In en, this message translates to:
  /// **'Then approve them in People'**
  String get desktopHubPairAsk;

  /// Under the QR on Pair a phone: when its code stops working (10 minutes; up to five phones may ask with it)
  ///
  /// In en, this message translates to:
  /// **'Works until {time}'**
  String desktopHubPairUntil(String time);

  /// Button: a fresh pairing code (each lasts 10 minutes)
  ///
  /// In en, this message translates to:
  /// **'New code'**
  String get desktopHubPairNew;

  /// The tray icon's tooltip while this computer is the hub
  ///
  /// In en, this message translates to:
  /// **'Camstead hub'**
  String get desktopHubTrayTooltip;

  /// No description provided for @desktopHubTrayOpen.
  ///
  /// In en, this message translates to:
  /// **'Open Camstead'**
  String get desktopHubTrayOpen;

  /// The tray menu: stops the hub and quits the app
  ///
  /// In en, this message translates to:
  /// **'Quit Camstead'**
  String get desktopHubTrayQuit;

  /// ADR 0109, packaging: a Settings row on a computer when mycamstead.com has a newer version for it (the row's value is that version, like 0.2.0); it opens the download page in the browser
  ///
  /// In en, this message translates to:
  /// **'Update available'**
  String get desktopUpdateAvailable;

  /// No description provided for @desktopUseAsHubOffHelper.
  ///
  /// In en, this message translates to:
  /// **'Other devices lose these cameras.'**
  String get desktopUseAsHubOffHelper;

  /// No description provided for @desktopErrorDiskFull.
  ///
  /// In en, this message translates to:
  /// **'This computer is full'**
  String get desktopErrorDiskFull;

  /// No description provided for @desktopClipStoppedDisk.
  ///
  /// In en, this message translates to:
  /// **'This computer is full · Saved'**
  String get desktopClipStoppedDisk;

  /// No description provided for @desktopHubRecordingTitle.
  ///
  /// In en, this message translates to:
  /// **'Record to this computer'**
  String get desktopHubRecordingTitle;

  /// No description provided for @desktopStorageFree.
  ///
  /// In en, this message translates to:
  /// **'{size} free on this computer'**
  String desktopStorageFree(String size);

  /// No description provided for @desktopAdminHubLogin.
  ///
  /// In en, this message translates to:
  /// **'This computer signs in with it'**
  String get desktopAdminHubLogin;

  /// No description provided for @desktopAdminNotHubNetwork.
  ///
  /// In en, this message translates to:
  /// **'This computer isn\'t on that network'**
  String get desktopAdminNotHubNetwork;

  /// No description provided for @desktopTimeFollowsHub.
  ///
  /// In en, this message translates to:
  /// **'It follows this computer\'s time zone'**
  String get desktopTimeFollowsHub;

  /// No description provided for @desktopAdminSecuredNote.
  ///
  /// In en, this message translates to:
  /// **'Only this computer knows its password'**
  String get desktopAdminSecuredNote;

  /// No description provided for @desktopAdminResetConfirm2.
  ///
  /// In en, this message translates to:
  /// **'Remove it from this computer?'**
  String get desktopAdminResetConfirm2;

  /// No description provided for @desktopTimeSync.
  ///
  /// In en, this message translates to:
  /// **'Cameras follow this computer'**
  String get desktopTimeSync;

  /// No description provided for @desktopTimeFollows.
  ///
  /// In en, this message translates to:
  /// **'Follows this computer\'s time zone'**
  String get desktopTimeFollows;

  /// No description provided for @desktopActivityTimeOn.
  ///
  /// In en, this message translates to:
  /// **'Cameras follow this computer\'s time'**
  String get desktopActivityTimeOn;

  /// No description provided for @desktopCamerasPasswordHelper.
  ///
  /// In en, this message translates to:
  /// **'It stays on this computer'**
  String get desktopCamerasPasswordHelper;

  /// No description provided for @desktopCloudPasswordKept.
  ///
  /// In en, this message translates to:
  /// **'Kept on this computer, sent only to {maker}'**
  String desktopCloudPasswordKept(String maker);

  /// No description provided for @desktopTuyaSecretKept.
  ///
  /// In en, this message translates to:
  /// **'Kept on this computer to sign requests to Tuya'**
  String get desktopTuyaSecretKept;

  /// No description provided for @desktopVerkadaKeyKept.
  ///
  /// In en, this message translates to:
  /// **'Kept on this computer, sent only to Verkada'**
  String get desktopVerkadaKeyKept;

  /// No description provided for @desktopCameraWifiCantFollow.
  ///
  /// In en, this message translates to:
  /// **'This computer couldn\'t follow it'**
  String get desktopCameraWifiCantFollow;

  /// No description provided for @desktopCameraWifiLostHelper.
  ///
  /// In en, this message translates to:
  /// **'Is this computer on {ssid}?'**
  String desktopCameraWifiLostHelper(String ssid);

  /// No description provided for @desktopCameraWifiPickFootnote.
  ///
  /// In en, this message translates to:
  /// **'Pick a network this computer is on'**
  String get desktopCameraWifiPickFootnote;

  /// No description provided for @desktopMoveCamerasLeft.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera still on this computer} other{{count} cameras still on this computer}}'**
  String desktopMoveCamerasLeft(int count);

  /// No description provided for @desktopPairingMoveHelper.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera from this computer goes to {hub}.} other{{count} cameras from this computer go to {hub}.}}'**
  String desktopPairingMoveHelper(int count, String hub);

  /// No description provided for @desktopLockForgotHelper.
  ///
  /// In en, this message translates to:
  /// **'This computer\'s cameras are removed and you\'re signed out.'**
  String get desktopLockForgotHelper;

  /// No description provided for @detectionTitle.
  ///
  /// In en, this message translates to:
  /// **'Detection'**
  String get detectionTitle;

  /// No description provided for @detectionHint.
  ///
  /// In en, this message translates to:
  /// **'What counts, how much and where'**
  String get detectionHint;

  /// No description provided for @detectionUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This camera can\'t change detection'**
  String get detectionUnsupported;

  /// No description provided for @detectionOwnerOnly.
  ///
  /// In en, this message translates to:
  /// **'Only the owner changes these'**
  String get detectionOwnerOnly;

  /// No description provided for @detectionAlwaysOn.
  ///
  /// In en, this message translates to:
  /// **'Always on'**
  String get detectionAlwaysOn;

  /// No description provided for @detectionSensitivity.
  ///
  /// In en, this message translates to:
  /// **'Sensitivity'**
  String get detectionSensitivity;

  /// No description provided for @detectionDelay.
  ///
  /// In en, this message translates to:
  /// **'Delay'**
  String get detectionDelay;

  /// No description provided for @detectionSeconds.
  ///
  /// In en, this message translates to:
  /// **'{n} s'**
  String detectionSeconds(int n);

  /// No description provided for @detectionZone.
  ///
  /// In en, this message translates to:
  /// **'Zone'**
  String get detectionZone;

  /// No description provided for @detectionZoneWhole.
  ///
  /// In en, this message translates to:
  /// **'Whole picture'**
  String get detectionZoneWhole;

  /// No description provided for @detectionZonePart.
  ///
  /// In en, this message translates to:
  /// **'{percent} % of the picture'**
  String detectionZonePart(int percent);

  /// No description provided for @detectionZoneNone.
  ///
  /// In en, this message translates to:
  /// **'Nowhere'**
  String get detectionZoneNone;

  /// No description provided for @detectionZoneTitle.
  ///
  /// In en, this message translates to:
  /// **'{kind} zone'**
  String detectionZoneTitle(String kind);

  /// No description provided for @detectionZoneHelper.
  ///
  /// In en, this message translates to:
  /// **'Paint where it counts'**
  String get detectionZoneHelper;

  /// No description provided for @detectionZoneDraw.
  ///
  /// In en, this message translates to:
  /// **'Draw'**
  String get detectionZoneDraw;

  /// No description provided for @detectionZoneErase.
  ///
  /// In en, this message translates to:
  /// **'Erase'**
  String get detectionZoneErase;

  /// No description provided for @detectionZoneAll.
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get detectionZoneAll;

  /// No description provided for @detectionZoneClear.
  ///
  /// In en, this message translates to:
  /// **'Clear'**
  String get detectionZoneClear;

  /// No description provided for @detectionNoPicture.
  ///
  /// In en, this message translates to:
  /// **'No picture right now'**
  String get detectionNoPicture;

  /// No description provided for @detectionSize.
  ///
  /// In en, this message translates to:
  /// **'Object size'**
  String get detectionSize;

  /// No description provided for @detectionSizeAny.
  ///
  /// In en, this message translates to:
  /// **'Any size'**
  String get detectionSizeAny;

  /// No description provided for @detectionSizeCustom.
  ///
  /// In en, this message translates to:
  /// **'Custom'**
  String get detectionSizeCustom;

  /// No description provided for @detectionSizeHelper.
  ///
  /// In en, this message translates to:
  /// **'Smaller or larger ones don\'t count'**
  String get detectionSizeHelper;

  /// No description provided for @detectionSizeWidth.
  ///
  /// In en, this message translates to:
  /// **'Width'**
  String get detectionSizeWidth;

  /// No description provided for @detectionSizeHeight.
  ///
  /// In en, this message translates to:
  /// **'Height'**
  String get detectionSizeHeight;

  /// No description provided for @detectionSizeRange.
  ///
  /// In en, this message translates to:
  /// **'{min} to {max} %'**
  String detectionSizeRange(int min, int max);

  /// No description provided for @detectionSizeReset.
  ///
  /// In en, this message translates to:
  /// **'Any size'**
  String get detectionSizeReset;

  /// No description provided for @detectionPeriods.
  ///
  /// In en, this message translates to:
  /// **'By time of day'**
  String get detectionPeriods;

  /// No description provided for @detectionPeriodsHelper.
  ///
  /// In en, this message translates to:
  /// **'Its own sensitivity at these times'**
  String get detectionPeriodsHelper;

  /// No description provided for @detectionPeriodsOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get detectionPeriodsOff;

  /// No description provided for @detectionPeriodsOn.
  ///
  /// In en, this message translates to:
  /// **'{n} on'**
  String detectionPeriodsOn(int n);

  /// No description provided for @detectionPeriodRange.
  ///
  /// In en, this message translates to:
  /// **'{start} to {end}'**
  String detectionPeriodRange(String start, String end);

  /// No description provided for @detectionPeriodStart.
  ///
  /// In en, this message translates to:
  /// **'Starts'**
  String get detectionPeriodStart;

  /// No description provided for @detectionPeriodEnd.
  ///
  /// In en, this message translates to:
  /// **'Ends'**
  String get detectionPeriodEnd;

  /// No description provided for @detectionSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved on the camera'**
  String get detectionSaved;

  /// No description provided for @detectionChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed elsewhere. Showing the latest'**
  String get detectionChanged;

  /// No description provided for @detectionMasks.
  ///
  /// In en, this message translates to:
  /// **'Privacy masks'**
  String get detectionMasks;

  /// No description provided for @detectionMasksHint.
  ///
  /// In en, this message translates to:
  /// **'Black out parts of the picture'**
  String get detectionMasksHint;

  /// No description provided for @detectionMasksUnsupported.
  ///
  /// In en, this message translates to:
  /// **'No masks on this camera'**
  String get detectionMasksUnsupported;

  /// No description provided for @detectionMasksOn.
  ///
  /// In en, this message translates to:
  /// **'Masks on'**
  String get detectionMasksOn;

  /// No description provided for @detectionMasksHelper.
  ///
  /// In en, this message translates to:
  /// **'Hidden in live video and recordings'**
  String get detectionMasksHelper;

  /// No description provided for @detectionMasksCount.
  ///
  /// In en, this message translates to:
  /// **'{n} of {max} areas'**
  String detectionMasksCount(int n, int max);

  /// No description provided for @detectionMasksAdd.
  ///
  /// In en, this message translates to:
  /// **'Add area'**
  String get detectionMasksAdd;

  /// No description provided for @detectionMasksArea.
  ///
  /// In en, this message translates to:
  /// **'Area {n}'**
  String detectionMasksArea(int n);

  /// No description provided for @detectionMasksDragHint.
  ///
  /// In en, this message translates to:
  /// **'Drag to move, corners to resize'**
  String get detectionMasksDragHint;

  /// No description provided for @detectionDiscardTitle.
  ///
  /// In en, this message translates to:
  /// **'Discard changes?'**
  String get detectionDiscardTitle;

  /// No description provided for @detectionDiscard.
  ///
  /// In en, this message translates to:
  /// **'Discard'**
  String get detectionDiscard;

  /// No description provided for @detectionKeepEditing.
  ///
  /// In en, this message translates to:
  /// **'Keep editing'**
  String get detectionKeepEditing;

  /// No description provided for @detectionHubTitle.
  ///
  /// In en, this message translates to:
  /// **'Motion zones'**
  String get detectionHubTitle;

  /// No description provided for @detectionHubHint.
  ///
  /// In en, this message translates to:
  /// **'Where motion counts'**
  String get detectionHubHint;

  /// No description provided for @detectionHubMasks.
  ///
  /// In en, this message translates to:
  /// **'Privacy zones'**
  String get detectionHubMasks;

  /// No description provided for @detectionHubMasksHint.
  ///
  /// In en, this message translates to:
  /// **'Hidden from pictures and alerts'**
  String get detectionHubMasksHint;

  /// No description provided for @detectionHubMasksOn.
  ///
  /// In en, this message translates to:
  /// **'Zones on'**
  String get detectionHubMasksOn;

  /// No description provided for @detectionHubMasksHelper.
  ///
  /// In en, this message translates to:
  /// **'Recordings still show these areas'**
  String get detectionHubMasksHelper;

  /// No description provided for @detectionHubPixels.
  ///
  /// In en, this message translates to:
  /// **'Every frame checked'**
  String get detectionHubPixels;

  /// No description provided for @detectionHubPixelsCpu.
  ///
  /// In en, this message translates to:
  /// **'Every frame checked · {cpu} % CPU'**
  String detectionHubPixelsCpu(String cpu);

  /// No description provided for @detectionHubKeyframes.
  ///
  /// In en, this message translates to:
  /// **'One picture checked every few seconds'**
  String get detectionHubKeyframes;

  /// No description provided for @detectionHubPositions.
  ///
  /// In en, this message translates to:
  /// **'Placed by what the camera sees'**
  String get detectionHubPositions;

  /// No description provided for @detectionHubH265.
  ///
  /// In en, this message translates to:
  /// **'H.265 video can\'t be checked'**
  String get detectionHubH265;

  /// No description provided for @detectionHubBattery.
  ///
  /// In en, this message translates to:
  /// **'Battery cameras can\'t be checked'**
  String get detectionHubBattery;

  /// No description provided for @detectionHubOnDemand.
  ///
  /// In en, this message translates to:
  /// **'This stream can\'t be checked'**
  String get detectionHubOnDemand;

  /// No description provided for @detectionHubNoStream.
  ///
  /// In en, this message translates to:
  /// **'No stream to check'**
  String get detectionHubNoStream;

  /// No description provided for @detectionHubNoDecoder.
  ///
  /// In en, this message translates to:
  /// **'Video can\'t be checked here'**
  String get detectionHubNoDecoder;

  /// No description provided for @detectionHubUpdate.
  ///
  /// In en, this message translates to:
  /// **'Update your hub'**
  String get detectionHubUpdate;

  /// No description provided for @detectionTuneTitle.
  ///
  /// In en, this message translates to:
  /// **'Tune this camera'**
  String get detectionTuneTitle;

  /// No description provided for @detectionTuneShort.
  ///
  /// In en, this message translates to:
  /// **'Tune camera'**
  String get detectionTuneShort;

  /// No description provided for @detectionTuneHint.
  ///
  /// In en, this message translates to:
  /// **'Fewer alerts you don\'t need'**
  String get detectionTuneHint;

  /// No description provided for @detectionTuneStep.
  ///
  /// In en, this message translates to:
  /// **'Step {n} of {count}'**
  String detectionTuneStep(int n, int count);

  /// No description provided for @detectionTuneNext.
  ///
  /// In en, this message translates to:
  /// **'Next'**
  String get detectionTuneNext;

  /// No description provided for @detectionTuneSkip.
  ///
  /// In en, this message translates to:
  /// **'Skip'**
  String get detectionTuneSkip;

  /// No description provided for @detectionTuneKindsTitle.
  ///
  /// In en, this message translates to:
  /// **'What matters here?'**
  String get detectionTuneKindsTitle;

  /// No description provided for @detectionTuneKindsHelper.
  ///
  /// In en, this message translates to:
  /// **'Turn off what you don\'t need'**
  String get detectionTuneKindsHelper;

  /// No description provided for @detectionTuneAreaTitle.
  ///
  /// In en, this message translates to:
  /// **'Where should it look?'**
  String get detectionTuneAreaTitle;

  /// Over chips (People, Pets, Vehicles, Motion) and the camera's picture: the area painted is for the chosen ones
  ///
  /// In en, this message translates to:
  /// **'Choose what, then paint where'**
  String get detectionTuneAreaHelper;

  /// No description provided for @detectionTuneAreaEmpty.
  ///
  /// In en, this message translates to:
  /// **'Paint some of the picture'**
  String get detectionTuneAreaEmpty;

  /// Everything was erased for this kind (People, Pets, Vehicles, Motion)
  ///
  /// In en, this message translates to:
  /// **'No area yet: {kind}'**
  String detectionTuneAreaNone(String kind);

  /// Some kinds' areas (People, Pets) weren't saved; the reason is a sentence of its own, like Camera is offline
  ///
  /// In en, this message translates to:
  /// **'{kinds} not saved. {reason}'**
  String detectionTuneAreaFailed(String kinds, String reason);

  /// No description provided for @detectionTuneSensitivityTitle.
  ///
  /// In en, this message translates to:
  /// **'How sensitive?'**
  String get detectionTuneSensitivityTitle;

  /// No description provided for @detectionTuneSensitivityHelper.
  ///
  /// In en, this message translates to:
  /// **'Lower means fewer alerts'**
  String get detectionTuneSensitivityHelper;

  /// No description provided for @detectionTuneDone.
  ///
  /// In en, this message translates to:
  /// **'Camera tuned'**
  String get detectionTuneDone;

  /// No description provided for @detectionTuneUnchanged.
  ///
  /// In en, this message translates to:
  /// **'Nothing changed'**
  String get detectionTuneUnchanged;

  /// No description provided for @detectionTuneKindsAiHelper.
  ///
  /// In en, this message translates to:
  /// **'Pick what Cloud AI describes'**
  String get detectionTuneKindsAiHelper;

  /// No description provided for @detectionTuneResult.
  ///
  /// In en, this message translates to:
  /// **'Events a day'**
  String get detectionTuneResult;

  /// No description provided for @detectionTuneResultValue.
  ///
  /// In en, this message translates to:
  /// **'{before} before · {after} now'**
  String detectionTuneResultValue(int before, int after);

  /// No description provided for @detectionBusyTune.
  ///
  /// In en, this message translates to:
  /// **'Tune {camera}'**
  String detectionBusyTune(String camera);

  /// No description provided for @detectionBusyEvents.
  ///
  /// In en, this message translates to:
  /// **'{count} events in 24 hours'**
  String detectionBusyEvents(int count);

  /// No description provided for @detectionBusyDismiss.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get detectionBusyDismiss;

  /// No description provided for @displayTitle.
  ///
  /// In en, this message translates to:
  /// **'Picture and video'**
  String get displayTitle;

  /// No description provided for @displayHint.
  ///
  /// In en, this message translates to:
  /// **'Resolution, image and overlay'**
  String get displayHint;

  /// No description provided for @displayGroupHd.
  ///
  /// In en, this message translates to:
  /// **'HD stream'**
  String get displayGroupHd;

  /// No description provided for @displayGroupSd.
  ///
  /// In en, this message translates to:
  /// **'Standard stream'**
  String get displayGroupSd;

  /// No description provided for @displayGroupPicture.
  ///
  /// In en, this message translates to:
  /// **'Picture'**
  String get displayGroupPicture;

  /// No description provided for @displayGroupImage.
  ///
  /// In en, this message translates to:
  /// **'Image'**
  String get displayGroupImage;

  /// No description provided for @displayGroupOverlay.
  ///
  /// In en, this message translates to:
  /// **'Overlay'**
  String get displayGroupOverlay;

  /// No description provided for @displayHdResolution.
  ///
  /// In en, this message translates to:
  /// **'HD resolution'**
  String get displayHdResolution;

  /// No description provided for @displaySdResolution.
  ///
  /// In en, this message translates to:
  /// **'Standard resolution'**
  String get displaySdResolution;

  /// No description provided for @displayHdKeyframe.
  ///
  /// In en, this message translates to:
  /// **'HD keyframes'**
  String get displayHdKeyframe;

  /// No description provided for @displaySdKeyframe.
  ///
  /// In en, this message translates to:
  /// **'Standard keyframes'**
  String get displaySdKeyframe;

  /// No description provided for @displayBrightness.
  ///
  /// In en, this message translates to:
  /// **'Brightness'**
  String get displayBrightness;

  /// No description provided for @displayContrast.
  ///
  /// In en, this message translates to:
  /// **'Contrast'**
  String get displayContrast;

  /// No description provided for @displaySaturation.
  ///
  /// In en, this message translates to:
  /// **'Saturation'**
  String get displaySaturation;

  /// No description provided for @displaySharpness.
  ///
  /// In en, this message translates to:
  /// **'Sharpness'**
  String get displaySharpness;

  /// No description provided for @displayHue.
  ///
  /// In en, this message translates to:
  /// **'Hue'**
  String get displayHue;

  /// No description provided for @displayBacklightLevel.
  ///
  /// In en, this message translates to:
  /// **'Backlight level'**
  String get displayBacklightLevel;

  /// No description provided for @displayDynamicRangeLevel.
  ///
  /// In en, this message translates to:
  /// **'Dynamic range level'**
  String get displayDynamicRangeLevel;

  /// No description provided for @displayGainMin.
  ///
  /// In en, this message translates to:
  /// **'Lowest gain'**
  String get displayGainMin;

  /// No description provided for @displayGainMax.
  ///
  /// In en, this message translates to:
  /// **'Highest gain'**
  String get displayGainMax;

  /// No description provided for @displayShutterMin.
  ///
  /// In en, this message translates to:
  /// **'Lowest shutter'**
  String get displayShutterMin;

  /// No description provided for @displayShutterMax.
  ///
  /// In en, this message translates to:
  /// **'Highest shutter'**
  String get displayShutterMax;

  /// No description provided for @displayConstantFrameRate.
  ///
  /// In en, this message translates to:
  /// **'Steady frame rate'**
  String get displayConstantFrameRate;

  /// No description provided for @displayResolution.
  ///
  /// In en, this message translates to:
  /// **'{width} × {height}'**
  String displayResolution(String width, String height);

  /// No description provided for @displayResolutionConfirm.
  ///
  /// In en, this message translates to:
  /// **'Change resolution?'**
  String get displayResolutionConfirm;

  /// No description provided for @displayResolutionConfirmHelper.
  ///
  /// In en, this message translates to:
  /// **'Live video and recordings restart.'**
  String get displayResolutionConfirmHelper;

  /// No description provided for @displayResolutionChange.
  ///
  /// In en, this message translates to:
  /// **'Change'**
  String get displayResolutionChange;

  /// No description provided for @displayRecordingStopped.
  ///
  /// In en, this message translates to:
  /// **'The picture changed · Saved'**
  String get displayRecordingStopped;

  /// No description provided for @doorbellTitle.
  ///
  /// In en, this message translates to:
  /// **'Someone\'s at the door'**
  String get doorbellTitle;

  /// No description provided for @doorbellQuiet.
  ///
  /// In en, this message translates to:
  /// **'Quiet hours: no sound'**
  String get doorbellQuiet;

  /// No description provided for @doorbellAnswer.
  ///
  /// In en, this message translates to:
  /// **'Answer'**
  String get doorbellAnswer;

  /// No description provided for @doorbellDismiss.
  ///
  /// In en, this message translates to:
  /// **'Dismiss'**
  String get doorbellDismiss;

  /// No description provided for @doorbellChannel.
  ///
  /// In en, this message translates to:
  /// **'Doorbell'**
  String get doorbellChannel;

  /// No description provided for @doorbellAlert.
  ///
  /// In en, this message translates to:
  /// **'Doorbell'**
  String get doorbellAlert;

  /// No description provided for @emailTitle.
  ///
  /// In en, this message translates to:
  /// **'Email alerts'**
  String get emailTitle;

  /// No description provided for @emailHint.
  ///
  /// In en, this message translates to:
  /// **'Sent by the camera'**
  String get emailHint;

  /// No description provided for @emailHubHint.
  ///
  /// In en, this message translates to:
  /// **'Sent by your hub'**
  String get emailHubHint;

  /// No description provided for @emailHubOwnerHint.
  ///
  /// In en, this message translates to:
  /// **'Sent by your hub, set by the owner'**
  String get emailHubOwnerHint;

  /// No description provided for @emailServerFirst.
  ///
  /// In en, this message translates to:
  /// **'Set a server first'**
  String get emailServerFirst;

  /// No description provided for @emailHubSetupFirst.
  ///
  /// In en, this message translates to:
  /// **'Needs a server, sender and recipient'**
  String get emailHubSetupFirst;

  /// No description provided for @emailNoDetections.
  ///
  /// In en, this message translates to:
  /// **'This camera reports no detections'**
  String get emailNoDetections;

  /// No description provided for @emailUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This camera can\'t send email'**
  String get emailUnsupported;

  /// No description provided for @emailOwnerOnly.
  ///
  /// In en, this message translates to:
  /// **'Only the owner changes these'**
  String get emailOwnerOnly;

  /// No description provided for @emailOn.
  ///
  /// In en, this message translates to:
  /// **'Send email'**
  String get emailOn;

  /// No description provided for @emailServerSection.
  ///
  /// In en, this message translates to:
  /// **'Mail server'**
  String get emailServerSection;

  /// No description provided for @emailServer.
  ///
  /// In en, this message translates to:
  /// **'Server'**
  String get emailServer;

  /// No description provided for @emailPort.
  ///
  /// In en, this message translates to:
  /// **'Port'**
  String get emailPort;

  /// No description provided for @emailEncrypted.
  ///
  /// In en, this message translates to:
  /// **'Encrypted'**
  String get emailEncrypted;

  /// No description provided for @emailEncryptedHelper.
  ///
  /// In en, this message translates to:
  /// **'TLS when the server offers it'**
  String get emailEncryptedHelper;

  /// No description provided for @emailSender.
  ///
  /// In en, this message translates to:
  /// **'Sender'**
  String get emailSender;

  /// No description provided for @emailSenderName.
  ///
  /// In en, this message translates to:
  /// **'Sender name'**
  String get emailSenderName;

  /// No description provided for @emailPassword.
  ///
  /// In en, this message translates to:
  /// **'Password'**
  String get emailPassword;

  /// No description provided for @emailPasswordSet.
  ///
  /// In en, this message translates to:
  /// **'Set'**
  String get emailPasswordSet;

  /// No description provided for @emailPasswordNotSet.
  ///
  /// In en, this message translates to:
  /// **'Not set'**
  String get emailPasswordNotSet;

  /// No description provided for @emailNotSet.
  ///
  /// In en, this message translates to:
  /// **'Not set'**
  String get emailNotSet;

  /// No description provided for @emailMasked.
  ///
  /// In en, this message translates to:
  /// **'The camera hides saved logins and addresses'**
  String get emailMasked;

  /// No description provided for @emailSendTo.
  ///
  /// In en, this message translates to:
  /// **'Send to'**
  String get emailSendTo;

  /// No description provided for @emailRecipient.
  ///
  /// In en, this message translates to:
  /// **'Recipient {n}'**
  String emailRecipient(int n);

  /// No description provided for @emailAdd.
  ///
  /// In en, this message translates to:
  /// **'Add'**
  String get emailAdd;

  /// No description provided for @emailAddRecipient.
  ///
  /// In en, this message translates to:
  /// **'Add recipient'**
  String get emailAddRecipient;

  /// No description provided for @emailAttach.
  ///
  /// In en, this message translates to:
  /// **'Attach'**
  String get emailAttach;

  /// No description provided for @emailAttachNone.
  ///
  /// In en, this message translates to:
  /// **'Nothing'**
  String get emailAttachNone;

  /// No description provided for @emailAttachPicture.
  ///
  /// In en, this message translates to:
  /// **'Picture'**
  String get emailAttachPicture;

  /// No description provided for @emailAttachVideo.
  ///
  /// In en, this message translates to:
  /// **'Video'**
  String get emailAttachVideo;

  /// No description provided for @emailEvery.
  ///
  /// In en, this message translates to:
  /// **'At most every'**
  String get emailEvery;

  /// No description provided for @emailSeconds.
  ///
  /// In en, this message translates to:
  /// **'{n} s'**
  String emailSeconds(int n);

  /// No description provided for @emailMinutes.
  ///
  /// In en, this message translates to:
  /// **'{n} min'**
  String emailMinutes(int n);

  /// No description provided for @emailHours.
  ///
  /// In en, this message translates to:
  /// **'{n} h'**
  String emailHours(int n);

  /// No description provided for @emailMailFor.
  ///
  /// In en, this message translates to:
  /// **'Mail for'**
  String get emailMailFor;

  /// No description provided for @emailAlways.
  ///
  /// In en, this message translates to:
  /// **'Always'**
  String get emailAlways;

  /// No description provided for @emailNever.
  ///
  /// In en, this message translates to:
  /// **'Never'**
  String get emailNever;

  /// No description provided for @emailHoursAWeek.
  ///
  /// In en, this message translates to:
  /// **'{n} h a week'**
  String emailHoursAWeek(int n);

  /// No description provided for @emailTimer.
  ///
  /// In en, this message translates to:
  /// **'Around the clock'**
  String get emailTimer;

  /// No description provided for @emailTest.
  ///
  /// In en, this message translates to:
  /// **'Send test'**
  String get emailTest;

  /// No description provided for @emailSaveToTest.
  ///
  /// In en, this message translates to:
  /// **'Save first to send a test'**
  String get emailSaveToTest;

  /// No description provided for @emailTestSent.
  ///
  /// In en, this message translates to:
  /// **'Test sent'**
  String get emailTestSent;

  /// No description provided for @emailTestUnreachable.
  ///
  /// In en, this message translates to:
  /// **'The server didn\'t answer'**
  String get emailTestUnreachable;

  /// No description provided for @emailTestLogin.
  ///
  /// In en, this message translates to:
  /// **'The server refused the login'**
  String get emailTestLogin;

  /// No description provided for @emailTestTls.
  ///
  /// In en, this message translates to:
  /// **'Encryption didn\'t work'**
  String get emailTestTls;

  /// No description provided for @emailTestRefused.
  ///
  /// In en, this message translates to:
  /// **'The server refused it'**
  String get emailTestRefused;

  /// No description provided for @emailTestFailed.
  ///
  /// In en, this message translates to:
  /// **'Test not sent'**
  String get emailTestFailed;

  /// No description provided for @emailSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get emailSaved;

  /// No description provided for @emailChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed elsewhere. Showing the latest'**
  String get emailChanged;

  /// No description provided for @emailUnsaved.
  ///
  /// In en, this message translates to:
  /// **'Discard changes?'**
  String get emailUnsaved;

  /// No description provided for @emailDiscard.
  ///
  /// In en, this message translates to:
  /// **'Discard'**
  String get emailDiscard;

  /// No description provided for @emailKeepEditing.
  ///
  /// In en, this message translates to:
  /// **'Keep editing'**
  String get emailKeepEditing;

  /// No description provided for @emailWeekTitle.
  ///
  /// In en, this message translates to:
  /// **'{name} hours'**
  String emailWeekTitle(String name);

  /// No description provided for @emailWeekHelper.
  ///
  /// In en, this message translates to:
  /// **'Tap or drag the hours'**
  String get emailWeekHelper;

  /// No description provided for @emailWeekAll.
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get emailWeekAll;

  /// No description provided for @emailWeekClear.
  ///
  /// In en, this message translates to:
  /// **'Clear'**
  String get emailWeekClear;

  /// No description provided for @emailHubTitle.
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get emailHubTitle;

  /// No description provided for @emailHubSettingsHint.
  ///
  /// In en, this message translates to:
  /// **'Alert emails from your hub'**
  String get emailHubSettingsHint;

  /// No description provided for @emailFrom.
  ///
  /// In en, this message translates to:
  /// **'From'**
  String get emailFrom;

  /// No description provided for @emailLogin.
  ///
  /// In en, this message translates to:
  /// **'Login'**
  String get emailLogin;

  /// No description provided for @emailLoginNone.
  ///
  /// In en, this message translates to:
  /// **'None'**
  String get emailLoginNone;

  /// No description provided for @emailSecurity.
  ///
  /// In en, this message translates to:
  /// **'Security'**
  String get emailSecurity;

  /// No description provided for @emailSecurityTls.
  ///
  /// In en, this message translates to:
  /// **'TLS'**
  String get emailSecurityTls;

  /// No description provided for @emailSecurityStarttls.
  ///
  /// In en, this message translates to:
  /// **'STARTTLS'**
  String get emailSecurityStarttls;

  /// No description provided for @emailSecurityNone.
  ///
  /// In en, this message translates to:
  /// **'None'**
  String get emailSecurityNone;

  /// No description provided for @emailSecurityNoneHelper.
  ///
  /// In en, this message translates to:
  /// **'Unencrypted. Only for a server at home'**
  String get emailSecurityNoneHelper;

  /// No description provided for @emailPicture.
  ///
  /// In en, this message translates to:
  /// **'Attach picture'**
  String get emailPicture;

  /// No description provided for @emailPictureHelper.
  ///
  /// In en, this message translates to:
  /// **'The event\'s picture, if there is one'**
  String get emailPictureHelper;

  /// No description provided for @emailCameras.
  ///
  /// In en, this message translates to:
  /// **'Cameras'**
  String get emailCameras;

  /// No description provided for @emailKindsOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get emailKindsOff;

  /// No description provided for @emailAwayFootnote.
  ///
  /// In en, this message translates to:
  /// **'Mail follows Away mode'**
  String get emailAwayFootnote;

  /// No description provided for @emailOwnCamera.
  ///
  /// In en, this message translates to:
  /// **'Mails by itself'**
  String get emailOwnCamera;

  /// No description provided for @emailLastSent.
  ///
  /// In en, this message translates to:
  /// **'Last mail'**
  String get emailLastSent;

  /// No description provided for @emailLastFailed.
  ///
  /// In en, this message translates to:
  /// **'Last mail failed'**
  String get emailLastFailed;

  /// No description provided for @emailHubServer.
  ///
  /// In en, this message translates to:
  /// **'Your hub\'s mail'**
  String get emailHubServer;

  /// No description provided for @emailHubServerNotSet.
  ///
  /// In en, this message translates to:
  /// **'Set up first'**
  String get emailHubServerNotSet;

  /// No description provided for @emailHubServerOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get emailHubServerOff;

  /// No description provided for @emailForThisCamera.
  ///
  /// In en, this message translates to:
  /// **'Mail from your hub'**
  String get emailForThisCamera;

  /// No description provided for @emailHubOnly.
  ///
  /// In en, this message translates to:
  /// **'A hub mails for cameras that can\'t.'**
  String get emailHubOnly;

  /// No description provided for @emailNeedsHubHint.
  ///
  /// In en, this message translates to:
  /// **'Only cameras that mail by themselves'**
  String get emailNeedsHubHint;

  /// No description provided for @emailActivitySaved.
  ///
  /// In en, this message translates to:
  /// **'Changed email alerts'**
  String get emailActivitySaved;

  /// No description provided for @emailInvalid.
  ///
  /// In en, this message translates to:
  /// **'Check the address'**
  String get emailInvalid;

  /// No description provided for @eventsTitle.
  ///
  /// In en, this message translates to:
  /// **'Events'**
  String get eventsTitle;

  /// No description provided for @eventsAll.
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get eventsAll;

  /// No description provided for @eventsAllCameras.
  ///
  /// In en, this message translates to:
  /// **'All cameras'**
  String get eventsAllCameras;

  /// No description provided for @eventsCameraTitle.
  ///
  /// In en, this message translates to:
  /// **'Show events from'**
  String get eventsCameraTitle;

  /// No description provided for @eventsEmptyTitle.
  ///
  /// In en, this message translates to:
  /// **'All quiet'**
  String get eventsEmptyTitle;

  /// No description provided for @eventsEmptyHelper.
  ///
  /// In en, this message translates to:
  /// **'Nothing happened here yet'**
  String get eventsEmptyHelper;

  /// No description provided for @eventsEnd.
  ///
  /// In en, this message translates to:
  /// **'That\'s everything'**
  String get eventsEnd;

  /// No description provided for @eventsWatchLive.
  ///
  /// In en, this message translates to:
  /// **'Watch live'**
  String get eventsWatchLive;

  /// No description provided for @eventsDelete.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get eventsDelete;

  /// No description provided for @eventsDeleteTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete this event?'**
  String get eventsDeleteTitle;

  /// No description provided for @eventsPlayClip.
  ///
  /// In en, this message translates to:
  /// **'Play clip'**
  String get eventsPlayClip;

  /// No description provided for @eventsKeepClip.
  ///
  /// In en, this message translates to:
  /// **'Keep clip'**
  String get eventsKeepClip;

  /// No description provided for @eventsKeptForever.
  ///
  /// In en, this message translates to:
  /// **'Never deleted'**
  String get eventsKeptForever;

  /// No description provided for @eventsExpires.
  ///
  /// In en, this message translates to:
  /// **'Deleted on {date}'**
  String eventsExpires(String date);

  /// No description provided for @eventsClip.
  ///
  /// In en, this message translates to:
  /// **'Event clip'**
  String get eventsClip;

  /// The event screen's expand button over its picture: opens the event's clip in History's player (seeking, Save, Trim, Share…; the owner, 2026-12-10)
  ///
  /// In en, this message translates to:
  /// **'Open clip'**
  String get eventsOpenClip;

  /// No description provided for @eventsWho.
  ///
  /// In en, this message translates to:
  /// **'{what, select, person{Someone} visitor{A visitor} pet{A pet} vehicle{A car} cry{Crying} sound{A loud sound} car{A car} truck{A truck} bus{A bus} motorcycle{A motorcycle} bicycle{A bicycle} dog{A dog} cat{A cat} bird{A bird} horse{A horse} sheep{A sheep} cow{A cow} bear{A bear} other{Movement}}'**
  String eventsWho(String what);

  /// An event as a sentence with the camera as its subject (the owner, 2026-12-05): any camera name reads right
  ///
  /// In en, this message translates to:
  /// **'{what, select, person{{camera} saw someone} visitor{Someone rang {camera}} pet{{camera} saw a pet} vehicle{{camera} saw a car} cry{{camera} heard crying} sound{{camera} heard a loud sound} car{{camera} saw a car} truck{{camera} saw a truck} bus{{camera} saw a bus} motorcycle{{camera} saw a motorcycle} bicycle{{camera} saw a bicycle} dog{{camera} saw a dog} cat{{camera} saw a cat} bird{{camera} saw a bird} horse{{camera} saw a horse} sheep{{camera} saw a sheep} cow{{camera} saw a cow} bear{{camera} saw a bear} other{{camera} saw movement}}'**
  String eventsSaw(String what, String camera);

  /// eventsSaw for an event still going on; no "now" in it: the Now chip beside it says that
  ///
  /// In en, this message translates to:
  /// **'{what, select, person{{camera} sees someone} visitor{Someone is ringing {camera}} pet{{camera} sees a pet} vehicle{{camera} sees a car} cry{{camera} hears crying} sound{{camera} hears a loud sound} car{{camera} sees a car} truck{{camera} sees a truck} bus{{camera} sees a bus} motorcycle{{camera} sees a motorcycle} bicycle{{camera} sees a bicycle} dog{{camera} sees a dog} cat{{camera} sees a cat} bird{{camera} sees a bird} horse{{camera} sees a horse} sheep{{camera} sees a sheep} cow{{camera} sees a cow} bear{{camera} sees a bear} other{{camera} sees movement}}'**
  String eventsSees(String what, String camera);

  /// No description provided for @ftpTitle.
  ///
  /// In en, this message translates to:
  /// **'FTP upload'**
  String get ftpTitle;

  /// No description provided for @ftpHint.
  ///
  /// In en, this message translates to:
  /// **'To your own server'**
  String get ftpHint;

  /// No description provided for @ftpUnsupported.
  ///
  /// In en, this message translates to:
  /// **'No FTP on this camera'**
  String get ftpUnsupported;

  /// No description provided for @ftpOn.
  ///
  /// In en, this message translates to:
  /// **'Upload'**
  String get ftpOn;

  /// No description provided for @ftpServerSection.
  ///
  /// In en, this message translates to:
  /// **'FTP server'**
  String get ftpServerSection;

  /// No description provided for @ftpMasked.
  ///
  /// In en, this message translates to:
  /// **'The camera hides the saved login'**
  String get ftpMasked;

  /// No description provided for @ftpFiles.
  ///
  /// In en, this message translates to:
  /// **'Files'**
  String get ftpFiles;

  /// No description provided for @ftpSecurity.
  ///
  /// In en, this message translates to:
  /// **'Security'**
  String get ftpSecurity;

  /// No description provided for @ftpSecurityFtps.
  ///
  /// In en, this message translates to:
  /// **'FTPS'**
  String get ftpSecurityFtps;

  /// No description provided for @ftpSecurityFtp.
  ///
  /// In en, this message translates to:
  /// **'FTP'**
  String get ftpSecurityFtp;

  /// No description provided for @ftpPlainHelper.
  ///
  /// In en, this message translates to:
  /// **'FTP sends the password unencrypted'**
  String get ftpPlainHelper;

  /// No description provided for @ftpTransfer.
  ///
  /// In en, this message translates to:
  /// **'Transfer'**
  String get ftpTransfer;

  /// No description provided for @ftpTransferAuto.
  ///
  /// In en, this message translates to:
  /// **'Auto'**
  String get ftpTransferAuto;

  /// No description provided for @ftpTransferPassive.
  ///
  /// In en, this message translates to:
  /// **'Passive'**
  String get ftpTransferPassive;

  /// No description provided for @ftpTransferActive.
  ///
  /// In en, this message translates to:
  /// **'Active'**
  String get ftpTransferActive;

  /// No description provided for @ftpUser.
  ///
  /// In en, this message translates to:
  /// **'User'**
  String get ftpUser;

  /// No description provided for @ftpAnonymous.
  ///
  /// In en, this message translates to:
  /// **'Anonymous login'**
  String get ftpAnonymous;

  /// No description provided for @ftpFolder.
  ///
  /// In en, this message translates to:
  /// **'Folder'**
  String get ftpFolder;

  /// No description provided for @ftpFolderTop.
  ///
  /// In en, this message translates to:
  /// **'Top folder'**
  String get ftpFolderTop;

  /// No description provided for @ftpUploadSection.
  ///
  /// In en, this message translates to:
  /// **'What to upload'**
  String get ftpUploadSection;

  /// No description provided for @ftpContentVideo.
  ///
  /// In en, this message translates to:
  /// **'Video'**
  String get ftpContentVideo;

  /// No description provided for @ftpContentPictures.
  ///
  /// In en, this message translates to:
  /// **'Pictures'**
  String get ftpContentPictures;

  /// No description provided for @ftpContentBoth.
  ///
  /// In en, this message translates to:
  /// **'Both'**
  String get ftpContentBoth;

  /// No description provided for @ftpQuality.
  ///
  /// In en, this message translates to:
  /// **'Quality'**
  String get ftpQuality;

  /// No description provided for @ftpQualityHd.
  ///
  /// In en, this message translates to:
  /// **'HD'**
  String get ftpQualityHd;

  /// No description provided for @ftpQualitySd.
  ///
  /// In en, this message translates to:
  /// **'Standard'**
  String get ftpQualitySd;

  /// No description provided for @ftpPictureEvery.
  ///
  /// In en, this message translates to:
  /// **'A picture every'**
  String get ftpPictureEvery;

  /// No description provided for @ftpUploadFor.
  ///
  /// In en, this message translates to:
  /// **'Upload for'**
  String get ftpUploadFor;

  /// No description provided for @ftpCloudRecording.
  ///
  /// In en, this message translates to:
  /// **'Cloud recording uses this upload'**
  String get ftpCloudRecording;

  /// No description provided for @ftpCloudRecordingHelper.
  ///
  /// In en, this message translates to:
  /// **'End its plan to use your own server'**
  String get ftpCloudRecordingHelper;

  /// No description provided for @ftpInUse.
  ///
  /// In en, this message translates to:
  /// **'Cloud recording uses the camera\'s FTP'**
  String get ftpInUse;

  /// No description provided for @ftpTestSent.
  ///
  /// In en, this message translates to:
  /// **'Test file sent'**
  String get ftpTestSent;

  /// No description provided for @ftpReplaceTitle.
  ///
  /// In en, this message translates to:
  /// **'Replace your FTP upload?'**
  String get ftpReplaceTitle;

  /// No description provided for @ftpReplaceHelper.
  ///
  /// In en, this message translates to:
  /// **'Cloud recording needs the camera\'s FTP'**
  String get ftpReplaceHelper;

  /// No description provided for @ftpReplace.
  ///
  /// In en, this message translates to:
  /// **'Replace'**
  String get ftpReplace;

  /// No description provided for @ftpReplaces.
  ///
  /// In en, this message translates to:
  /// **'Replaces your FTP upload'**
  String get ftpReplaces;

  /// No description provided for @historyStorageFreePhone.
  ///
  /// In en, this message translates to:
  /// **'{size} free on this phone'**
  String historyStorageFreePhone(String size);

  /// No description provided for @historyTitle.
  ///
  /// In en, this message translates to:
  /// **'History'**
  String get historyTitle;

  /// No description provided for @historyAll.
  ///
  /// In en, this message translates to:
  /// **'Recent'**
  String get historyAll;

  /// No description provided for @historySaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get historySaved;

  /// No description provided for @historyTimeline.
  ///
  /// In en, this message translates to:
  /// **'Day'**
  String get historyTimeline;

  /// No description provided for @historyRecording.
  ///
  /// In en, this message translates to:
  /// **'Recording'**
  String get historyRecording;

  /// No description provided for @historyManualRecording.
  ///
  /// In en, this message translates to:
  /// **'Manual recording'**
  String get historyManualRecording;

  /// No description provided for @historyContinuous.
  ///
  /// In en, this message translates to:
  /// **'24/7 video'**
  String get historyContinuous;

  /// No description provided for @historySavedEmpty.
  ///
  /// In en, this message translates to:
  /// **'Nothing saved yet'**
  String get historySavedEmpty;

  /// No description provided for @historySavedEmptyHelper.
  ///
  /// In en, this message translates to:
  /// **'Save a clip to keep it forever'**
  String get historySavedEmptyHelper;

  /// History with no events yet: a real empty moment, warm
  ///
  /// In en, this message translates to:
  /// **'All quiet so far'**
  String get historyQuietTitle;

  /// No description provided for @historyQuietHelper.
  ///
  /// In en, this message translates to:
  /// **'Alerts and clips show up here'**
  String get historyQuietHelper;

  /// No description provided for @historyQuietAction.
  ///
  /// In en, this message translates to:
  /// **'Watch live'**
  String get historyQuietAction;

  /// No description provided for @historyStorageSaved.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{No saved clips} =1{1 saved clip · {size}} other{{count} saved clips · {size}}}'**
  String historyStorageSaved(int count, String size);

  /// No description provided for @historyStorageFree.
  ///
  /// In en, this message translates to:
  /// **'{size} free on the hub'**
  String historyStorageFree(String size);

  /// No description provided for @historyStorageRule.
  ///
  /// In en, this message translates to:
  /// **'Saved clips stay. Others go after {days} days'**
  String historyStorageRule(int days);

  /// No description provided for @historyPlay.
  ///
  /// In en, this message translates to:
  /// **'Play'**
  String get historyPlay;

  /// No description provided for @historyPause.
  ///
  /// In en, this message translates to:
  /// **'Pause'**
  String get historyPause;

  /// No description provided for @historyReplay.
  ///
  /// In en, this message translates to:
  /// **'Replay'**
  String get historyReplay;

  /// No description provided for @historySpeed.
  ///
  /// In en, this message translates to:
  /// **'{speed}×'**
  String historySpeed(int speed);

  /// No description provided for @historyPosition.
  ///
  /// In en, this message translates to:
  /// **'{position} of {length}'**
  String historyPosition(String position, String length);

  /// No description provided for @historyLoading.
  ///
  /// In en, this message translates to:
  /// **'Getting the clip'**
  String get historyLoading;

  /// No description provided for @historySave.
  ///
  /// In en, this message translates to:
  /// **'Save'**
  String get historySave;

  /// No description provided for @historyRename.
  ///
  /// In en, this message translates to:
  /// **'Rename'**
  String get historyRename;

  /// No description provided for @historyRenameTitle.
  ///
  /// In en, this message translates to:
  /// **'Name this clip'**
  String get historyRenameTitle;

  /// No description provided for @historyRenameLabel.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get historyRenameLabel;

  /// No description provided for @historyTrim.
  ///
  /// In en, this message translates to:
  /// **'Trim'**
  String get historyTrim;

  /// No description provided for @historyTrimTitle.
  ///
  /// In en, this message translates to:
  /// **'Trim clip'**
  String get historyTrimTitle;

  /// No description provided for @historyTrimHelper.
  ///
  /// In en, this message translates to:
  /// **'Cuts snap to about 1 s'**
  String get historyTrimHelper;

  /// No description provided for @historyTrimStart.
  ///
  /// In en, this message translates to:
  /// **'Start'**
  String get historyTrimStart;

  /// No description provided for @historyTrimEnd.
  ///
  /// In en, this message translates to:
  /// **'End'**
  String get historyTrimEnd;

  /// No description provided for @historyTrimRange.
  ///
  /// In en, this message translates to:
  /// **'{start} to {end}'**
  String historyTrimRange(String start, String end);

  /// No description provided for @historyPreview.
  ///
  /// In en, this message translates to:
  /// **'Preview'**
  String get historyPreview;

  /// No description provided for @historySaveAsNew.
  ///
  /// In en, this message translates to:
  /// **'Save as new'**
  String get historySaveAsNew;

  /// No description provided for @historyReplace.
  ///
  /// In en, this message translates to:
  /// **'Replace'**
  String get historyReplace;

  /// No description provided for @historyShare.
  ///
  /// In en, this message translates to:
  /// **'Share'**
  String get historyShare;

  /// No description provided for @historyDelete.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get historyDelete;

  /// No description provided for @historyDeleteTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete this clip?'**
  String get historyDeleteTitle;

  /// No description provided for @historyDeleteHelper.
  ///
  /// In en, this message translates to:
  /// **'Its events keep their pictures'**
  String get historyDeleteHelper;

  /// No description provided for @historySavedToast.
  ///
  /// In en, this message translates to:
  /// **'Saved. Kept forever'**
  String get historySavedToast;

  /// No description provided for @historyUnsavedToast.
  ///
  /// In en, this message translates to:
  /// **'Removed from Saved'**
  String get historyUnsavedToast;

  /// No description provided for @historyRenamedToast.
  ///
  /// In en, this message translates to:
  /// **'Renamed'**
  String get historyRenamedToast;

  /// No description provided for @historyTrimmedNew.
  ///
  /// In en, this message translates to:
  /// **'New clip · {length}'**
  String historyTrimmedNew(String length);

  /// No description provided for @historyTrimmedReplace.
  ///
  /// In en, this message translates to:
  /// **'Trimmed to {length}'**
  String historyTrimmedReplace(String length);

  /// No description provided for @historyDeletedToast.
  ///
  /// In en, this message translates to:
  /// **'Clip deleted'**
  String get historyDeletedToast;

  /// No description provided for @historyOpen.
  ///
  /// In en, this message translates to:
  /// **'Open'**
  String get historyOpen;

  /// No description provided for @historyCamera.
  ///
  /// In en, this message translates to:
  /// **'Camera'**
  String get historyCamera;

  /// No description provided for @historyLength.
  ///
  /// In en, this message translates to:
  /// **'Length'**
  String get historyLength;

  /// No description provided for @historySize.
  ///
  /// In en, this message translates to:
  /// **'Size'**
  String get historySize;

  /// No description provided for @historyKeeps.
  ///
  /// In en, this message translates to:
  /// **'Keeps'**
  String get historyKeeps;

  /// No description provided for @historySearchHint.
  ///
  /// In en, this message translates to:
  /// **'Search events'**
  String get historySearchHint;

  /// No description provided for @historySearchClear.
  ///
  /// In en, this message translates to:
  /// **'Clear'**
  String get historySearchClear;

  /// No description provided for @historySearchNone.
  ///
  /// In en, this message translates to:
  /// **'Nothing found'**
  String get historySearchNone;

  /// No description provided for @historySearchNoneHint.
  ///
  /// In en, this message translates to:
  /// **'Try other words'**
  String get historySearchNoneHint;

  /// No description provided for @historySearchByWords.
  ///
  /// In en, this message translates to:
  /// **'Smart search finds more'**
  String get historySearchByWords;

  /// No description provided for @historySearchByPictures.
  ///
  /// In en, this message translates to:
  /// **'Found by what they show'**
  String get historySearchByPictures;

  /// ADR 0062, Add camera: a HomeKit camera's step, where the owner types or scans the 8-digit HomeKit setup code from the camera's label or box, so the hub can pair with it
  ///
  /// In en, this message translates to:
  /// **'Enter its setup code'**
  String get homekitTitle;

  /// Under homekitTitle: a HomeKit camera pairs with one controller, so it must be removed from Apple's Home app (or reset) before the hub can pair with it
  ///
  /// In en, this message translates to:
  /// **'Remove it from Apple Home first'**
  String get homekitHelper;

  /// A HomeKit camera that is paired with Apple Home already: on its row in the found list, and as the error when the hub couldn't pair with it (the hub's already_paired)
  ///
  /// In en, this message translates to:
  /// **'Remove it from Apple Home first'**
  String get homekitInAppleHome;

  /// Under the camera preview on the setup code step: the HomeKit QR code (X-HM://…) on the camera's label or box gives the code
  ///
  /// In en, this message translates to:
  /// **'Point at the code on its label'**
  String get homekitScanHelper;

  /// In the camera preview's place when the phone has no camera or no permission: the setup code can be typed
  ///
  /// In en, this message translates to:
  /// **'Type the code below instead'**
  String get homekitTypeInstead;

  /// Label of the field for the 8-digit HomeKit setup code
  ///
  /// In en, this message translates to:
  /// **'Setup code'**
  String get homekitCode;

  /// Hint in the setup code field: the code's format (digits as printed on HomeKit labels)
  ///
  /// In en, this message translates to:
  /// **'123-45-678'**
  String get homekitCodeHint;

  /// Button on the setup code step: the hub pairs with the HomeKit camera using the code
  ///
  /// In en, this message translates to:
  /// **'Pair'**
  String get homekitPair;

  /// The camera refused the setup code (the hub tries a refused code only once, then holds it 30 minutes)
  ///
  /// In en, this message translates to:
  /// **'Wrong setup code'**
  String get homekitWrongCode;

  /// What was typed or scanned isn't an 8-digit HomeKit setup code (or is one HomeKit never uses, like 12345678)
  ///
  /// In en, this message translates to:
  /// **'Not a setup code'**
  String get homekitBadCode;

  /// Apple's HomeKit, as a camera's kind on the found list (a proper name: keep it)
  ///
  /// In en, this message translates to:
  /// **'HomeKit'**
  String get homekitBrand;

  /// No description provided for @homesNoticeChannel.
  ///
  /// In en, this message translates to:
  /// **'Hub notices'**
  String get homesNoticeChannel;

  /// No description provided for @homesNoticeRejoined.
  ///
  /// In en, this message translates to:
  /// **'Owner rejoined'**
  String get homesNoticeRejoined;

  /// No description provided for @homesNoticeMemberRejoined.
  ///
  /// In en, this message translates to:
  /// **'Back on a new phone'**
  String get homesNoticeMemberRejoined;

  /// No description provided for @homesNoticeOther.
  ///
  /// In en, this message translates to:
  /// **'Hub notice'**
  String get homesNoticeOther;

  /// No description provided for @homesTitle.
  ///
  /// In en, this message translates to:
  /// **'Your homes'**
  String get homesTitle;

  /// No description provided for @homesOnPhone.
  ///
  /// In en, this message translates to:
  /// **'On this device'**
  String get homesOnPhone;

  /// No description provided for @homesNotOnPhone.
  ///
  /// In en, this message translates to:
  /// **'Not on this device'**
  String get homesNotOnPhone;

  /// No description provided for @homesRejoin.
  ///
  /// In en, this message translates to:
  /// **'Rejoin'**
  String get homesRejoin;

  /// No description provided for @homesNotHome.
  ///
  /// In en, this message translates to:
  /// **'Connect to home Wi-Fi'**
  String get homesNotHome;

  /// No description provided for @homesEmpty.
  ///
  /// In en, this message translates to:
  /// **'No linked homes yet.'**
  String get homesEmpty;

  /// No description provided for @homesFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t load your homes.'**
  String get homesFailed;

  /// No description provided for @homesRejoined.
  ///
  /// In en, this message translates to:
  /// **'You\'re back as owner'**
  String get homesRejoined;

  /// No description provided for @homesRejoinedMember.
  ///
  /// In en, this message translates to:
  /// **'You\'re back'**
  String get homesRejoinedMember;

  /// No description provided for @homesEmptyHelper.
  ///
  /// In en, this message translates to:
  /// **'Ask the owner for an invite.'**
  String get homesEmptyHelper;

  /// No description provided for @homesScanInvite.
  ///
  /// In en, this message translates to:
  /// **'Scan invite'**
  String get homesScanInvite;

  /// Signed in, but no hub knows this account. Under it, the homes found on this Wi-Fi, to ask their owner to join
  ///
  /// In en, this message translates to:
  /// **'This account has no home yet.'**
  String get homesNone;

  /// Header over the hubs found on the phone's own network
  ///
  /// In en, this message translates to:
  /// **'On this Wi-Fi'**
  String get homesNearby;

  /// No description provided for @homesNearbyLooking.
  ///
  /// In en, this message translates to:
  /// **'Looking for your home'**
  String get homesNearbyLooking;

  /// No description provided for @homesNearbyNothing.
  ///
  /// In en, this message translates to:
  /// **'No home found here'**
  String get homesNearbyNothing;

  /// No description provided for @homesNearbyNothingHelper.
  ///
  /// In en, this message translates to:
  /// **'Connect to home Wi-Fi, then retry.'**
  String get homesNearbyNothingHelper;

  /// iPhone only, under "Connect to home Wi-Fi, then retry.". Local Network is the name of iOS's own switch, on the page Open settings opens
  ///
  /// In en, this message translates to:
  /// **'Already on it? Turn on Local Network.'**
  String get homesNearbyLocalNetwork;

  /// Under a hub on this Wi-Fi that isn't linked to anyone's account, so there is nobody to ask
  ///
  /// In en, this message translates to:
  /// **'Only an invite works here'**
  String get homesNearbyClosed;

  /// No description provided for @homesAskWaiting.
  ///
  /// In en, this message translates to:
  /// **'Waiting for the owner'**
  String get homesAskWaiting;

  /// Settings, Account and Requests are the app's own words, in the order the owner taps them on their phone
  ///
  /// In en, this message translates to:
  /// **'They approve in Settings, Account, Requests.'**
  String get homesAskWaitingHelper;

  /// No description provided for @homesAskJoining.
  ///
  /// In en, this message translates to:
  /// **'Joining {home}'**
  String homesAskJoining(String home);

  /// No description provided for @homesAskApproved.
  ///
  /// In en, this message translates to:
  /// **'The owner said yes'**
  String get homesAskApproved;

  /// No description provided for @homesAskApprovedHelper.
  ///
  /// In en, this message translates to:
  /// **'The hub didn\'t answer. Try again.'**
  String get homesAskApprovedHelper;

  /// No description provided for @homesFirstTitle.
  ///
  /// In en, this message translates to:
  /// **'Want to sign in?'**
  String get homesFirstTitle;

  /// No description provided for @homesFirstHelper.
  ///
  /// In en, this message translates to:
  /// **'Optional. Finds homes you already have.'**
  String get homesFirstHelper;

  /// No description provided for @homesFirstHelperPaired.
  ///
  /// In en, this message translates to:
  /// **'Optional. Gets you back on a new phone.'**
  String get homesFirstHelperPaired;

  /// No description provided for @homesFirstNotNow.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get homesFirstNotNow;

  /// No description provided for @homesRequests.
  ///
  /// In en, this message translates to:
  /// **'Requests'**
  String get homesRequests;

  /// No description provided for @homesRequestsWaiting.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 waiting} other{{count} waiting}}'**
  String homesRequestsWaiting(int count);

  /// No description provided for @homesRestore.
  ///
  /// In en, this message translates to:
  /// **'Restore'**
  String get homesRestore;

  /// No description provided for @homesRestoreTitle.
  ///
  /// In en, this message translates to:
  /// **'Restore your homes'**
  String get homesRestoreTitle;

  /// No description provided for @homesRestoreHelper.
  ///
  /// In en, this message translates to:
  /// **'Sign in to find your hubs.'**
  String get homesRestoreHelper;

  /// No description provided for @homesRestoreAtHome.
  ///
  /// In en, this message translates to:
  /// **'Rejoin works on home Wi-Fi.'**
  String get homesRestoreAtHome;

  /// No description provided for @homesSignedInAs.
  ///
  /// In en, this message translates to:
  /// **'Signed in as {who}'**
  String homesSignedInAs(String who);

  /// No description provided for @homesSwitchAccount.
  ///
  /// In en, this message translates to:
  /// **'Switch account'**
  String get homesSwitchAccount;

  /// No description provided for @homesAccount.
  ///
  /// In en, this message translates to:
  /// **'Account'**
  String get homesAccount;

  /// No description provided for @homesNotLinked.
  ///
  /// In en, this message translates to:
  /// **'Not linked'**
  String get homesNotLinked;

  /// No description provided for @homesLinkTitle.
  ///
  /// In en, this message translates to:
  /// **'Link to your account?'**
  String get homesLinkTitle;

  /// No description provided for @homesLinkHelper.
  ///
  /// In en, this message translates to:
  /// **'Rejoin from home after a reinstall.'**
  String get homesLinkHelper;

  /// No description provided for @homesLink.
  ///
  /// In en, this message translates to:
  /// **'Link'**
  String get homesLink;

  /// No description provided for @homesLinked.
  ///
  /// In en, this message translates to:
  /// **'Hub linked'**
  String get homesLinked;

  /// No description provided for @homesUnlinkTitle.
  ///
  /// In en, this message translates to:
  /// **'Unlink this hub?'**
  String get homesUnlinkTitle;

  /// No description provided for @homesUnlinkHelper.
  ///
  /// In en, this message translates to:
  /// **'Rejoining from home stops working.'**
  String get homesUnlinkHelper;

  /// No description provided for @homesUnlink.
  ///
  /// In en, this message translates to:
  /// **'Unlink'**
  String get homesUnlink;

  /// No description provided for @homesUnlinked.
  ///
  /// In en, this message translates to:
  /// **'Hub unlinked'**
  String get homesUnlinked;

  /// No description provided for @homesSignInFirst.
  ///
  /// In en, this message translates to:
  /// **'Sign in first'**
  String get homesSignInFirst;

  /// No description provided for @homesSignIn.
  ///
  /// In en, this message translates to:
  /// **'Sign in'**
  String get homesSignIn;

  /// The link sheet while it asks whose the hub is
  ///
  /// In en, this message translates to:
  /// **'Checking your hub'**
  String get homesHubLinkChecking;

  /// Sheet before linking the hub to the signed-in account, which a cloud plan needs. Opened from cloud recording, Plus and Cloud AI, so the person goes on with what they were doing
  ///
  /// In en, this message translates to:
  /// **'Link this hub?'**
  String get homesHubLinkTitle;

  /// homesHubLinkTitle in Phone only, where the hub runs inside the app
  ///
  /// In en, this message translates to:
  /// **'Link this phone?'**
  String get homesHubLinkTitlePhone;

  /// No description provided for @homesHubLinkHelper.
  ///
  /// In en, this message translates to:
  /// **'Your plan then covers its cameras.'**
  String get homesHubLinkHelper;

  /// Under the email of the signed-in account, the one the hub gets linked to
  ///
  /// In en, this message translates to:
  /// **'Your account'**
  String get homesHubLinkYours;

  /// Under the masked email of the account the hub is linked to now
  ///
  /// In en, this message translates to:
  /// **'Linked now'**
  String get homesHubLinkTheirs;

  /// No description provided for @homesHubLinkOther.
  ///
  /// In en, this message translates to:
  /// **'Linked to another account'**
  String get homesHubLinkOther;

  /// No description provided for @homesHubLinkOtherHelper.
  ///
  /// In en, this message translates to:
  /// **'Moving it ends that link.'**
  String get homesHubLinkOtherHelper;

  /// Links the hub to the signed-in account instead of the other one
  ///
  /// In en, this message translates to:
  /// **'Move here'**
  String get homesHubLinkMove;

  /// No description provided for @homesHubLinkNotOwner.
  ///
  /// In en, this message translates to:
  /// **'Only the owner can link'**
  String get homesHubLinkNotOwner;

  /// No description provided for @homesHubLinkNotOwnerHelper.
  ///
  /// In en, this message translates to:
  /// **'Ask them to open this page.'**
  String get homesHubLinkNotOwnerHelper;

  /// No description provided for @homesHubLinkSignedOut.
  ///
  /// In en, this message translates to:
  /// **'Sign in to link'**
  String get homesHubLinkSignedOut;

  /// No description provided for @homesHubLinkSignedOutHelper.
  ///
  /// In en, this message translates to:
  /// **'Plans belong to your account.'**
  String get homesHubLinkSignedOutHelper;

  /// The hub was started with --no-cloud, so it can't be linked to an account
  ///
  /// In en, this message translates to:
  /// **'This hub avoids the cloud'**
  String get homesHubLinkNoCloud;

  /// No description provided for @homesHubLinkNoCloudHelper.
  ///
  /// In en, this message translates to:
  /// **'Start it without --no-cloud first.'**
  String get homesHubLinkNoCloudHelper;

  /// No description provided for @homesHubLinkCloudOffline.
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach Camstead'**
  String get homesHubLinkCloudOffline;

  /// No description provided for @homesHubLinkCloudOfflineHelper.
  ///
  /// In en, this message translates to:
  /// **'Check your internet, then retry.'**
  String get homesHubLinkCloudOfflineHelper;

  /// No description provided for @homesHubLinkOffline.
  ///
  /// In en, this message translates to:
  /// **'The hub isn\'t answering'**
  String get homesHubLinkOffline;

  /// No description provided for @homesHubLinkOfflineHelper.
  ///
  /// In en, this message translates to:
  /// **'Check that it\'s on, then retry.'**
  String get homesHubLinkOfflineHelper;

  /// No description provided for @homesHubLinkOfflinePhone.
  ///
  /// In en, this message translates to:
  /// **'Something didn\'t answer'**
  String get homesHubLinkOfflinePhone;

  /// No description provided for @homesHubLinkOfflineHelperPhone.
  ///
  /// In en, this message translates to:
  /// **'Retry in a moment.'**
  String get homesHubLinkOfflineHelperPhone;

  /// No description provided for @homesHubLinkNotNow.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get homesHubLinkNotNow;

  /// Card first on cloud recording, Plus and Cloud AI while the hub isn't linked to the account, beside Link
  ///
  /// In en, this message translates to:
  /// **'Hub not linked yet'**
  String get homesHubLinkCard;

  /// No description provided for @homesHubLinkCardPhone.
  ///
  /// In en, this message translates to:
  /// **'This phone isn\'t linked'**
  String get homesHubLinkCardPhone;

  /// No description provided for @homesHubLinkCardHelper.
  ///
  /// In en, this message translates to:
  /// **'Cloud plans need the link.'**
  String get homesHubLinkCardHelper;

  /// No description provided for @homesLinkFirst.
  ///
  /// In en, this message translates to:
  /// **'Link the hub first'**
  String get homesLinkFirst;

  /// No description provided for @homesNeedsPlus.
  ///
  /// In en, this message translates to:
  /// **'Needs Plus'**
  String get homesNeedsPlus;

  /// No description provided for @homesGetPlus.
  ///
  /// In en, this message translates to:
  /// **'Get Plus'**
  String get homesGetPlus;

  /// No description provided for @homesBackup.
  ///
  /// In en, this message translates to:
  /// **'Backup'**
  String get homesBackup;

  /// No description provided for @homesBackupSwitch.
  ///
  /// In en, this message translates to:
  /// **'Back up to cloud'**
  String get homesBackupSwitch;

  /// No description provided for @homesBackupHelper.
  ///
  /// In en, this message translates to:
  /// **'Encrypted. Only your code opens it.'**
  String get homesBackupHelper;

  /// No description provided for @homesBackupLast.
  ///
  /// In en, this message translates to:
  /// **'Last backup {when}'**
  String homesBackupLast(String when);

  /// No description provided for @homesBackupNever.
  ///
  /// In en, this message translates to:
  /// **'No backup yet'**
  String get homesBackupNever;

  /// No description provided for @homesBackupTooLarge.
  ///
  /// In en, this message translates to:
  /// **'Too large to back up'**
  String get homesBackupTooLarge;

  /// No description provided for @homesBackUp.
  ///
  /// In en, this message translates to:
  /// **'Back up'**
  String get homesBackUp;

  /// No description provided for @homesBackedUp.
  ///
  /// In en, this message translates to:
  /// **'Backed up'**
  String get homesBackedUp;

  /// No description provided for @homesBackupOn.
  ///
  /// In en, this message translates to:
  /// **'Backups on'**
  String get homesBackupOn;

  /// No description provided for @homesBackupOff.
  ///
  /// In en, this message translates to:
  /// **'Backups off'**
  String get homesBackupOff;

  /// No description provided for @homesBackupOffTitle.
  ///
  /// In en, this message translates to:
  /// **'Turn off backup?'**
  String get homesBackupOffTitle;

  /// No description provided for @homesBackupOffHelper.
  ///
  /// In en, this message translates to:
  /// **'Choose what happens to the cloud copy.'**
  String get homesBackupOffHelper;

  /// No description provided for @homesCopyDelete.
  ///
  /// In en, this message translates to:
  /// **'Delete copy'**
  String get homesCopyDelete;

  /// No description provided for @homesCopyKeep.
  ///
  /// In en, this message translates to:
  /// **'Keep copy'**
  String get homesCopyKeep;

  /// No description provided for @homesCopy.
  ///
  /// In en, this message translates to:
  /// **'Cloud copy'**
  String get homesCopy;

  /// No description provided for @homesCopyDeleteShort.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get homesCopyDeleteShort;

  /// No description provided for @homesCopyTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete cloud copy?'**
  String get homesCopyTitle;

  /// No description provided for @homesCopyHelper.
  ///
  /// In en, this message translates to:
  /// **'You can\'t restore from it any more.'**
  String get homesCopyHelper;

  /// No description provided for @homesCopyDeleted.
  ///
  /// In en, this message translates to:
  /// **'Cloud copy deleted'**
  String get homesCopyDeleted;

  /// No description provided for @homesCopyNone.
  ///
  /// In en, this message translates to:
  /// **'No copy in this account'**
  String get homesCopyNone;

  /// No description provided for @homesRecoveryCode.
  ///
  /// In en, this message translates to:
  /// **'Recovery code'**
  String get homesRecoveryCode;

  /// No description provided for @homesCodeTitle.
  ///
  /// In en, this message translates to:
  /// **'Save your recovery code'**
  String get homesCodeTitle;

  /// No description provided for @homesCodeHelper.
  ///
  /// In en, this message translates to:
  /// **'Only this code opens your backups.'**
  String get homesCodeHelper;

  /// No description provided for @homesCodeCopy.
  ///
  /// In en, this message translates to:
  /// **'Copy'**
  String get homesCodeCopy;

  /// No description provided for @homesCodeCopied.
  ///
  /// In en, this message translates to:
  /// **'Code copied'**
  String get homesCodeCopied;

  /// No description provided for @homesCodeSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved it'**
  String get homesCodeSaved;

  /// No description provided for @homesRestoreSection.
  ///
  /// In en, this message translates to:
  /// **'Restore a backup'**
  String get homesRestoreSection;

  /// No description provided for @homesRestoreFresh.
  ///
  /// In en, this message translates to:
  /// **'Only on a hub with no cameras.'**
  String get homesRestoreFresh;

  /// No description provided for @homesFindBackups.
  ///
  /// In en, this message translates to:
  /// **'Find backups'**
  String get homesFindBackups;

  /// No description provided for @homesNoBackups.
  ///
  /// In en, this message translates to:
  /// **'No backups yet.'**
  String get homesNoBackups;

  /// No description provided for @homesBackupCameras.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera} other{{count} cameras}}'**
  String homesBackupCameras(int count);

  /// No description provided for @homesRestorableUntil.
  ///
  /// In en, this message translates to:
  /// **'Until {date}'**
  String homesRestorableUntil(String date);

  /// No description provided for @homesRestoreSheet.
  ///
  /// In en, this message translates to:
  /// **'Restore {hub}?'**
  String homesRestoreSheet(String hub);

  /// No description provided for @homesRestoreSheetHelper.
  ///
  /// In en, this message translates to:
  /// **'This hub restarts as the old one.'**
  String get homesRestoreSheetHelper;

  /// No description provided for @homesCodeLabel.
  ///
  /// In en, this message translates to:
  /// **'Recovery code'**
  String get homesCodeLabel;

  /// No description provided for @homesRestoreAction.
  ///
  /// In en, this message translates to:
  /// **'Restore'**
  String get homesRestoreAction;

  /// No description provided for @homesRestored.
  ///
  /// In en, this message translates to:
  /// **'Hub restored'**
  String get homesRestored;

  /// No description provided for @homesClaimTitle.
  ///
  /// In en, this message translates to:
  /// **'Belongs to another home'**
  String get homesClaimTitle;

  /// No description provided for @homesClaimHelper.
  ///
  /// In en, this message translates to:
  /// **'Ask its owner, or reset it.'**
  String get homesClaimHelper;

  /// No description provided for @homesAskOwner.
  ///
  /// In en, this message translates to:
  /// **'Ask owner'**
  String get homesAskOwner;

  /// No description provided for @homesTakeOver.
  ///
  /// In en, this message translates to:
  /// **'Take over'**
  String get homesTakeOver;

  /// No description provided for @homesRequestSent.
  ///
  /// In en, this message translates to:
  /// **'Request sent'**
  String get homesRequestSent;

  /// No description provided for @homesTakeOverTitle.
  ///
  /// In en, this message translates to:
  /// **'Reset the camera first'**
  String get homesTakeOverTitle;

  /// No description provided for @homesTakeOverStep1.
  ///
  /// In en, this message translates to:
  /// **'Hold its reset button until it restarts.'**
  String get homesTakeOverStep1;

  /// No description provided for @homesTakeOverStep2.
  ///
  /// In en, this message translates to:
  /// **'Then add it again here.'**
  String get homesTakeOverStep2;

  /// No description provided for @homesPasswordIfSet.
  ///
  /// In en, this message translates to:
  /// **'Password, if you set one'**
  String get homesPasswordIfSet;

  /// No description provided for @homesAddAgain.
  ///
  /// In en, this message translates to:
  /// **'Add again'**
  String get homesAddAgain;

  /// No description provided for @homesRequestsTitle.
  ///
  /// In en, this message translates to:
  /// **'Requests'**
  String get homesRequestsTitle;

  /// No description provided for @homesIncoming.
  ///
  /// In en, this message translates to:
  /// **'Asking to join'**
  String get homesIncoming;

  /// No description provided for @homesOutgoing.
  ///
  /// In en, this message translates to:
  /// **'Your requests'**
  String get homesOutgoing;

  /// No description provided for @homesNoRequests.
  ///
  /// In en, this message translates to:
  /// **'No requests.'**
  String get homesNoRequests;

  /// No description provided for @homesApprove.
  ///
  /// In en, this message translates to:
  /// **'Approve'**
  String get homesApprove;

  /// No description provided for @homesDeny.
  ///
  /// In en, this message translates to:
  /// **'Deny'**
  String get homesDeny;

  /// No description provided for @homesJoin.
  ///
  /// In en, this message translates to:
  /// **'Join'**
  String get homesJoin;

  /// No description provided for @homesStatePending.
  ///
  /// In en, this message translates to:
  /// **'Waiting'**
  String get homesStatePending;

  /// No description provided for @homesStateApproved.
  ///
  /// In en, this message translates to:
  /// **'Approved'**
  String get homesStateApproved;

  /// No description provided for @homesStateDenied.
  ///
  /// In en, this message translates to:
  /// **'Denied'**
  String get homesStateDenied;

  /// No description provided for @homesStateExpired.
  ///
  /// In en, this message translates to:
  /// **'Expired'**
  String get homesStateExpired;

  /// No description provided for @homesApproveTitle.
  ///
  /// In en, this message translates to:
  /// **'Approve {name}?'**
  String homesApproveTitle(String name);

  /// No description provided for @homesApproveHelper.
  ///
  /// In en, this message translates to:
  /// **'They see {camera} only.'**
  String homesApproveHelper(String camera);

  /// No description provided for @homesApproved.
  ///
  /// In en, this message translates to:
  /// **'Invite sent'**
  String get homesApproved;

  /// No description provided for @homesDenied.
  ///
  /// In en, this message translates to:
  /// **'Request denied'**
  String get homesDenied;

  /// No description provided for @homesJoined.
  ///
  /// In en, this message translates to:
  /// **'Joined'**
  String get homesJoined;

  /// No description provided for @homesApproveElsewhere.
  ///
  /// In en, this message translates to:
  /// **'Approve from the owner\'s device'**
  String get homesApproveElsewhere;

  /// No description provided for @homesHistory.
  ///
  /// In en, this message translates to:
  /// **'Alert history'**
  String get homesHistory;

  /// No description provided for @homesHistoryEmpty.
  ///
  /// In en, this message translates to:
  /// **'No alerts yet'**
  String get homesHistoryEmpty;

  /// No description provided for @homesHistoryKept.
  ///
  /// In en, this message translates to:
  /// **'{days, plural, =1{Kept for a day} other{Kept {days} days}}'**
  String homesHistoryKept(int days);

  /// No description provided for @homesHistoryOff.
  ///
  /// In en, this message translates to:
  /// **'New alerts aren\'t kept.'**
  String get homesHistoryOff;

  /// Alert history on a free plan, which keeps the last day: what Plus keeps (30), beside Get Plus
  ///
  /// In en, this message translates to:
  /// **'Plus keeps {days} days'**
  String homesHistoryPlusKeeps(int days);

  /// No description provided for @homesMore.
  ///
  /// In en, this message translates to:
  /// **'Load more'**
  String get homesMore;

  /// No description provided for @homesSync.
  ///
  /// In en, this message translates to:
  /// **'Sync settings'**
  String get homesSync;

  /// No description provided for @homesSyncHelper.
  ///
  /// In en, this message translates to:
  /// **'Appearance on all your devices'**
  String get homesSyncHelper;

  /// No description provided for @hubRecordingTitle.
  ///
  /// In en, this message translates to:
  /// **'Record to the hub'**
  String get hubRecordingTitle;

  /// No description provided for @hubRecordingTitlePhone.
  ///
  /// In en, this message translates to:
  /// **'Record to this phone'**
  String get hubRecordingTitlePhone;

  /// No description provided for @hubRecordingPhoneNote.
  ///
  /// In en, this message translates to:
  /// **'Records only while Camstead is open'**
  String get hubRecordingPhoneNote;

  /// No description provided for @hubRecordingSettingsHint.
  ///
  /// In en, this message translates to:
  /// **'Events, 24/7 or a schedule'**
  String get hubRecordingSettingsHint;

  /// No description provided for @hubRecordingRecord.
  ///
  /// In en, this message translates to:
  /// **'Record'**
  String get hubRecordingRecord;

  /// No description provided for @hubRecordingOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get hubRecordingOff;

  /// No description provided for @hubRecordingEvents.
  ///
  /// In en, this message translates to:
  /// **'Events'**
  String get hubRecordingEvents;

  /// No description provided for @hubRecordingAllDay.
  ///
  /// In en, this message translates to:
  /// **'24/7'**
  String get hubRecordingAllDay;

  /// No description provided for @hubRecordingSchedule.
  ///
  /// In en, this message translates to:
  /// **'Schedule'**
  String get hubRecordingSchedule;

  /// No description provided for @hubRecordingOffHint.
  ///
  /// In en, this message translates to:
  /// **'No video. Events keep their pictures'**
  String get hubRecordingOffHint;

  /// No description provided for @hubRecordingEventsHint.
  ///
  /// In en, this message translates to:
  /// **'A clip for each event'**
  String get hubRecordingEventsHint;

  /// No description provided for @hubRecordingAllDayHint.
  ///
  /// In en, this message translates to:
  /// **'Every minute, plus event clips'**
  String get hubRecordingAllDayHint;

  /// No description provided for @hubRecordingScheduleHint.
  ///
  /// In en, this message translates to:
  /// **'Every minute while it\'s on'**
  String get hubRecordingScheduleHint;

  /// No description provided for @hubRecordingBattery.
  ///
  /// In en, this message translates to:
  /// **'Battery cameras record events only'**
  String get hubRecordingBattery;

  /// No description provided for @hubRecordingWhen.
  ///
  /// In en, this message translates to:
  /// **'When'**
  String get hubRecordingWhen;

  /// No description provided for @hubRecordingVideo.
  ///
  /// In en, this message translates to:
  /// **'Video'**
  String get hubRecordingVideo;

  /// No description provided for @hubRecordingSingleStream.
  ///
  /// In en, this message translates to:
  /// **'Records HD while someone watches HD'**
  String get hubRecordingSingleStream;

  /// No description provided for @hubRecordingKeep.
  ///
  /// In en, this message translates to:
  /// **'Keep for'**
  String get hubRecordingKeep;

  /// No description provided for @hubRecordingDays.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 day} other{{count} days}}'**
  String hubRecordingDays(int count);

  /// No description provided for @hubRecordingStatusOff.
  ///
  /// In en, this message translates to:
  /// **'Recording is off'**
  String get hubRecordingStatusOff;

  /// No description provided for @hubRecordingStatusEvents.
  ///
  /// In en, this message translates to:
  /// **'Recording events'**
  String get hubRecordingStatusEvents;

  /// No description provided for @hubRecordingStatusCapturing.
  ///
  /// In en, this message translates to:
  /// **'Recording now'**
  String get hubRecordingStatusCapturing;

  /// No description provided for @hubRecordingStatusIdle.
  ///
  /// In en, this message translates to:
  /// **'Waiting for the schedule'**
  String get hubRecordingStatusIdle;

  /// No description provided for @hubRecordingSince.
  ///
  /// In en, this message translates to:
  /// **'Since {time}'**
  String hubRecordingSince(String time);

  /// No description provided for @hubRecordingStored.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 minute kept} other{{count} minutes kept}} · {size}'**
  String hubRecordingStored(int count, String size);

  /// No description provided for @hubRecordingNoVideo.
  ///
  /// In en, this message translates to:
  /// **'No video from the camera'**
  String get hubRecordingNoVideo;

  /// No description provided for @hubRecordingPrivacy.
  ///
  /// In en, this message translates to:
  /// **'Privacy mode'**
  String get hubRecordingPrivacy;

  /// No description provided for @hubRecordingDiskFull.
  ///
  /// In en, this message translates to:
  /// **'Disk full'**
  String get hubRecordingDiskFull;

  /// No description provided for @hubRecordingHubPaused.
  ///
  /// In en, this message translates to:
  /// **'Hub not running'**
  String get hubRecordingHubPaused;

  /// No description provided for @hubRecordingAppPaused.
  ///
  /// In en, this message translates to:
  /// **'App not running'**
  String get hubRecordingAppPaused;

  /// Title of the Set up a hub screen, from Welcome and from Phone only away from home: the ways to get a hub at home (ADR 0103)
  ///
  /// In en, this message translates to:
  /// **'Set up a hub'**
  String get hubSetupTitle;

  /// One line under the Set up a hub title: what a hub at home adds
  ///
  /// In en, this message translates to:
  /// **'Watch your cameras from anywhere'**
  String get hubSetupIntro;

  /// Set up a hub: the hub on a Mac, Windows PC or Linux; opens the page with mycamstead.com's hub link
  ///
  /// In en, this message translates to:
  /// **'On a computer'**
  String get hubSetupComputer;

  /// No description provided for @hubSetupComputerHelper.
  ///
  /// In en, this message translates to:
  /// **'Mac, Windows or Linux, always on'**
  String get hubSetupComputerHelper;

  /// Set up a hub, Android only: make this phone the home's hub (Settings, Hub, Use as hub)
  ///
  /// In en, this message translates to:
  /// **'Use this phone'**
  String get hubSetupThisPhone;

  /// No description provided for @hubSetupThisPhoneHelper.
  ///
  /// In en, this message translates to:
  /// **'Kept plugged in at home, as the hub'**
  String get hubSetupThisPhoneHelper;

  /// Button at the end of Set up a hub and On a computer: the hub is running, so pair with it (opens Pair)
  ///
  /// In en, this message translates to:
  /// **'It\'s running'**
  String get hubSetupRunning;

  /// On a computer, step 1 of 3
  ///
  /// In en, this message translates to:
  /// **'Open the page on a computer at home'**
  String get hubSetupStepOpen;

  /// On a computer, step 2 of 3
  ///
  /// In en, this message translates to:
  /// **'Follow its steps to start the hub'**
  String get hubSetupStepFollow;

  /// On a computer, step 3 of 3
  ///
  /// In en, this message translates to:
  /// **'Pair with the code it shows'**
  String get hubSetupStepPair;

  /// Button: signed in, Camstead emails the link to the account's address; signed out, it opens a mail draft
  ///
  /// In en, this message translates to:
  /// **'Email me'**
  String get hubSetupEmailMe;

  /// Under Email me when signed in: the account's own address
  ///
  /// In en, this message translates to:
  /// **'Sends it to {email}'**
  String hubSetupEmailTo(String email);

  /// Under Email me when not signed in: a mail draft with the link, to any address
  ///
  /// In en, this message translates to:
  /// **'Opens an email to send yourself'**
  String get hubSetupEmailDraft;

  /// Button: copies the hub page's link
  ///
  /// In en, this message translates to:
  /// **'Copy'**
  String get hubSetupCopy;

  /// No description provided for @hubSetupCopied.
  ///
  /// In en, this message translates to:
  /// **'Link copied'**
  String get hubSetupCopied;

  /// Toast after Camstead emailed the link; the address is masked by the cloud
  ///
  /// In en, this message translates to:
  /// **'Sent to {email}'**
  String hubSetupSent(String email);

  /// Toast when the account already got 3 of these emails today
  ///
  /// In en, this message translates to:
  /// **'Sent enough for today'**
  String get hubSetupLimited;

  /// Subject of the mail draft and of the share sheet's text (signed out)
  ///
  /// In en, this message translates to:
  /// **'Set up your Camstead hub'**
  String get hubSetupMailSubject;

  /// Body of the mail draft and of the shared text (signed out); the same steps as the cloud's email, contracts/homes.md section 8
  ///
  /// In en, this message translates to:
  /// **'Your hub, on a computer at home\n\n1. On a computer that stays on at home, open {link}\n2. Follow the steps for your Mac, Windows PC or Linux.\n3. Start the hub. It shows a QR code.\n4. In the Camstead app, tap Pair hub and scan the code.\n\nAn old Android phone can be the hub too. The page shows how.'**
  String hubSetupMailBody(String link);

  /// Set up a hub's one line in Phone only (owner, 2026-12-05): what a hub adds over this phone
  ///
  /// In en, this message translates to:
  /// **'Alerts and recording with Camstead closed'**
  String get hubSetupIntroPhone;

  /// Set up a hub, step 1 of 4: the device that stays on at home as the hub
  ///
  /// In en, this message translates to:
  /// **'Pick what stays home'**
  String get hubSetupStepPick;

  /// Step 2 of 4: the app (or the hub alone) on that device, from mycamstead.com/hub
  ///
  /// In en, this message translates to:
  /// **'Get Camstead on it'**
  String get hubSetupStepGet;

  /// Step 3 of 4: the button that makes that device the hub
  ///
  /// In en, this message translates to:
  /// **'Make it the hub'**
  String get hubSetupStepMake;

  /// Step 4 of 4 on a phone or Mac: scan the QR the new hub shows
  ///
  /// In en, this message translates to:
  /// **'Scan its code'**
  String get hubSetupStepScan;

  /// Step 4 of 4 where this device can't scan (Windows, Linux): the hub's link
  ///
  /// In en, this message translates to:
  /// **'Pair with it'**
  String get hubSetupStepPairLink;

  /// Step 1 choice: a Raspberry Pi or another Linux box with no screen, running the hub alone (mycamstead.com/hub#linux)
  ///
  /// In en, this message translates to:
  /// **'A Raspberry Pi'**
  String get hubSetupPi;

  /// No description provided for @hubSetupPiHelper.
  ///
  /// In en, this message translates to:
  /// **'Or any Linux server'**
  String get hubSetupPiHelper;

  /// Step 2 for A computer at home (mycamstead.com/hub#computer)
  ///
  /// In en, this message translates to:
  /// **'Download Camstead on that computer'**
  String get hubSetupGetComputer;

  /// Step 2 for An old Android phone (mycamstead.com/hub#android)
  ///
  /// In en, this message translates to:
  /// **'Install Camstead on that phone'**
  String get hubSetupGetAndroid;

  /// Step 2 for A Raspberry Pi (mycamstead.com/hub#linux: Docker, or the download)
  ///
  /// In en, this message translates to:
  /// **'Install the hub with Docker'**
  String get hubSetupGetPi;

  /// Step 2's button: the share sheet with mycamstead.com/hub#<section>, to open on the other device
  ///
  /// In en, this message translates to:
  /// **'Send link'**
  String get hubSetupSendLink;

  /// What Send link and a signed-out Email me send: the page for the device picked in step 1
  ///
  /// In en, this message translates to:
  /// **'Set up your Camstead hub: {link}'**
  String hubSetupShareText(String link);

  /// Step 3 on a computer: Welcome's Get started makes that computer the hub (pairingGetStarted)
  ///
  /// In en, this message translates to:
  /// **'Open Camstead and tap Get started'**
  String get hubSetupMakeComputer;

  /// Step 3 on an old Android phone: Welcome's Get started, then Settings, This phone, Use as hub (settingsUseAsHub)
  ///
  /// In en, this message translates to:
  /// **'Get started, then Use as hub in Settings'**
  String get hubSetupMakeAndroid;

  /// Step 3 on a Raspberry Pi: docker compose up, or camstead-hub run
  ///
  /// In en, this message translates to:
  /// **'Start it as the page shows'**
  String get hubSetupMakePi;

  /// Step 4 on a computer: Settings, Hub, Pair a phone shows the QR (desktopHubPairPhone)
  ///
  /// In en, this message translates to:
  /// **'Find Pair a phone in its Settings'**
  String get hubSetupScanComputer;

  /// Step 4 on an old Android phone: Settings, Hub, Invite shows the QR (sharingInvite)
  ///
  /// In en, this message translates to:
  /// **'Find Invite in its Hub settings'**
  String get hubSetupScanAndroid;

  /// Step 4 on a Raspberry Pi: camstead-hub prints the QR (Docker: in its logs)
  ///
  /// In en, this message translates to:
  /// **'It prints a code when it starts'**
  String get hubSetupScanPi;

  /// Under step 4 in Phone only: after pairing, Move your cameras? moves this phone's cameras to the hub (pairingMoveTitle)
  ///
  /// In en, this message translates to:
  /// **'Then your cameras move to it'**
  String get hubSetupMoveNext;

  /// Step 4's button on a phone or Mac: opens Pair's scanner (on Windows and Linux it says pairingPairHub)
  ///
  /// In en, this message translates to:
  /// **'Scan code'**
  String get hubSetupScan;

  /// ADR 0101: the note under Ivideon's sign-in title: an Ivideon camera with its RTSP or ONVIF turned on can be added by its address instead, with no cloud. One line
  ///
  /// In en, this message translates to:
  /// **'Works on your Wi-Fi without the app\'s cloud'**
  String get ivideonRtspNote;

  /// No description provided for @lightTitle.
  ///
  /// In en, this message translates to:
  /// **'Floodlight'**
  String get lightTitle;

  /// No description provided for @lightHint.
  ///
  /// In en, this message translates to:
  /// **'Brightness and when it turns on'**
  String get lightHint;

  /// No description provided for @lightUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This camera has no floodlight'**
  String get lightUnsupported;

  /// No description provided for @lightBrightness.
  ///
  /// In en, this message translates to:
  /// **'Brightness'**
  String get lightBrightness;

  /// No description provided for @lightPercent.
  ///
  /// In en, this message translates to:
  /// **'{n} %'**
  String lightPercent(int n);

  /// No description provided for @lightTurnsOn.
  ///
  /// In en, this message translates to:
  /// **'Turns on'**
  String get lightTurnsOn;

  /// No description provided for @lightModeOff.
  ///
  /// In en, this message translates to:
  /// **'Only by hand'**
  String get lightModeOff;

  /// No description provided for @lightModeMotion.
  ///
  /// In en, this message translates to:
  /// **'Motion at night'**
  String get lightModeMotion;

  /// No description provided for @lightModeNight.
  ///
  /// In en, this message translates to:
  /// **'With night vision'**
  String get lightModeNight;

  /// No description provided for @lightModeSchedule.
  ///
  /// In en, this message translates to:
  /// **'On a schedule'**
  String get lightModeSchedule;

  /// No description provided for @lightModeOther.
  ///
  /// In en, this message translates to:
  /// **'Set in another app'**
  String get lightModeOther;

  /// No description provided for @lightFrom.
  ///
  /// In en, this message translates to:
  /// **'From'**
  String get lightFrom;

  /// No description provided for @lightUntil.
  ///
  /// In en, this message translates to:
  /// **'Until'**
  String get lightUntil;

  /// No description provided for @lightTriggers.
  ///
  /// In en, this message translates to:
  /// **'When it sees'**
  String get lightTriggers;

  /// No description provided for @lightStaysOn.
  ///
  /// In en, this message translates to:
  /// **'Stays on'**
  String get lightStaysOn;

  /// No description provided for @lightSeconds.
  ///
  /// In en, this message translates to:
  /// **'{n} s'**
  String lightSeconds(int n);

  /// No description provided for @lightMinutes.
  ///
  /// In en, this message translates to:
  /// **'{n} min'**
  String lightMinutes(int n);

  /// No description provided for @lightSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get lightSaved;

  /// No description provided for @lightChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed elsewhere. Showing the latest'**
  String get lightChanged;

  /// Live view, when this phone can't decode any stream the camera sends: the camera sends H.265 only (hub error codec_unsupported, ADR 0049). Also the toast text for that error.
  ///
  /// In en, this message translates to:
  /// **'Can\'t play this video'**
  String get liveCodecUnsupported;

  /// Under liveCodecUnsupported in live view: what the owner can do, in the camera's own settings (its app or web page)
  ///
  /// In en, this message translates to:
  /// **'Switch the camera\'s format'**
  String get liveCodecUnsupportedHelper;

  /// A live grid tile whose camera sends H.265 only, on a phone that can't decode it (ADR 0049)
  ///
  /// In en, this message translates to:
  /// **'Can\'t play H.265'**
  String get liveCodecGrid;

  /// No description provided for @liveRelayWarning.
  ///
  /// In en, this message translates to:
  /// **'Relay data 80% used'**
  String get liveRelayWarning;

  /// No description provided for @liveRelayHd.
  ///
  /// In en, this message translates to:
  /// **'HD uses relay data faster'**
  String get liveRelayHd;

  /// No description provided for @liveReconnecting.
  ///
  /// In en, this message translates to:
  /// **'Reconnecting…'**
  String get liveReconnecting;

  /// No description provided for @liveRelayBack.
  ///
  /// In en, this message translates to:
  /// **'Relay added. Back within a minute'**
  String get liveRelayBack;

  /// No description provided for @liveRelayResets.
  ///
  /// In en, this message translates to:
  /// **'Live video resumes {date}'**
  String liveRelayResets(String date);

  /// No description provided for @liveBadge.
  ///
  /// In en, this message translates to:
  /// **'LIVE'**
  String get liveBadge;

  /// No description provided for @liveHd.
  ///
  /// In en, this message translates to:
  /// **'HD'**
  String get liveHd;

  /// No description provided for @liveSwitchHd.
  ///
  /// In en, this message translates to:
  /// **'Switch to HD'**
  String get liveSwitchHd;

  /// No description provided for @liveSwitchSd.
  ///
  /// In en, this message translates to:
  /// **'Switch to standard'**
  String get liveSwitchSd;

  /// No description provided for @liveStatusSd.
  ///
  /// In en, this message translates to:
  /// **'Live · Standard'**
  String get liveStatusSd;

  /// No description provided for @liveStatusHd.
  ///
  /// In en, this message translates to:
  /// **'Live · HD'**
  String get liveStatusHd;

  /// No description provided for @liveConnecting.
  ///
  /// In en, this message translates to:
  /// **'Connecting'**
  String get liveConnecting;

  /// Live view status while the hub is reached through the helper (away from home).
  ///
  /// In en, this message translates to:
  /// **'Connecting away from home'**
  String get liveConnectingAway;

  /// No description provided for @liveFullscreen.
  ///
  /// In en, this message translates to:
  /// **'Full screen'**
  String get liveFullscreen;

  /// No description provided for @liveExitFullscreen.
  ///
  /// In en, this message translates to:
  /// **'Exit full screen'**
  String get liveExitFullscreen;

  /// No description provided for @livePtz.
  ///
  /// In en, this message translates to:
  /// **'Move camera'**
  String get livePtz;

  /// No description provided for @livePtzHelper.
  ///
  /// In en, this message translates to:
  /// **'Drag to look around'**
  String get livePtzHelper;

  /// No description provided for @liveSnapshot.
  ///
  /// In en, this message translates to:
  /// **'Snapshot'**
  String get liveSnapshot;

  /// No description provided for @liveSiren.
  ///
  /// In en, this message translates to:
  /// **'Siren'**
  String get liveSiren;

  /// No description provided for @liveSirenHint.
  ///
  /// In en, this message translates to:
  /// **'Hold to sound'**
  String get liveSirenHint;

  /// No description provided for @livePrivacy.
  ///
  /// In en, this message translates to:
  /// **'Privacy mode'**
  String get livePrivacy;

  /// No description provided for @livePrivacyHint.
  ///
  /// In en, this message translates to:
  /// **'Pauses video and alerts'**
  String get livePrivacyHint;

  /// No description provided for @livePrivacyOn.
  ///
  /// In en, this message translates to:
  /// **'Privacy on'**
  String get livePrivacyOn;

  /// No description provided for @livePrivacyAsleep.
  ///
  /// In en, this message translates to:
  /// **'Camera is asleep'**
  String get livePrivacyAsleep;

  /// No description provided for @livePrivacyTurnOff.
  ///
  /// In en, this message translates to:
  /// **'Turn off'**
  String get livePrivacyTurnOff;

  /// No description provided for @liveLight.
  ///
  /// In en, this message translates to:
  /// **'Floodlight'**
  String get liveLight;

  /// No description provided for @liveLightHint.
  ///
  /// In en, this message translates to:
  /// **'Lights up the scene'**
  String get liveLightHint;

  /// No description provided for @liveLightBrightness.
  ///
  /// In en, this message translates to:
  /// **'Brightness {percent}%'**
  String liveLightBrightness(int percent);

  /// No description provided for @liveSirenOn.
  ///
  /// In en, this message translates to:
  /// **'Siren on for 10 s'**
  String get liveSirenOn;

  /// No description provided for @liveSirenStop.
  ///
  /// In en, this message translates to:
  /// **'Stop'**
  String get liveSirenStop;

  /// No description provided for @liveSirenOff.
  ///
  /// In en, this message translates to:
  /// **'Siren off'**
  String get liveSirenOff;

  /// No description provided for @liveHdFailed.
  ///
  /// In en, this message translates to:
  /// **'HD isn\'t available now'**
  String get liveHdFailed;

  /// No description provided for @liveRecent.
  ///
  /// In en, this message translates to:
  /// **'Recent'**
  String get liveRecent;

  /// Action beside a camera's Recent events: opens History showing only this camera
  ///
  /// In en, this message translates to:
  /// **'See all'**
  String get liveSeeAll;

  /// Under Recent on a camera's live view when it has no events
  ///
  /// In en, this message translates to:
  /// **'No events yet'**
  String get liveNoEvents;

  /// No description provided for @liveMute.
  ///
  /// In en, this message translates to:
  /// **'Mute'**
  String get liveMute;

  /// No description provided for @liveUnmute.
  ///
  /// In en, this message translates to:
  /// **'Sound'**
  String get liveUnmute;

  /// No description provided for @liveTalk.
  ///
  /// In en, this message translates to:
  /// **'Talk'**
  String get liveTalk;

  /// No description provided for @liveStopTalk.
  ///
  /// In en, this message translates to:
  /// **'Stop talking'**
  String get liveStopTalk;

  /// No description provided for @liveAnswerNoTalk.
  ///
  /// In en, this message translates to:
  /// **'Talk isn\'t available here'**
  String get liveAnswerNoTalk;

  /// No description provided for @liveNoSound.
  ///
  /// In en, this message translates to:
  /// **'No sound on this computer'**
  String get liveNoSound;

  /// No description provided for @liveMicSettings.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get liveMicSettings;

  /// No description provided for @liveRecord.
  ///
  /// In en, this message translates to:
  /// **'Record'**
  String get liveRecord;

  /// No description provided for @liveOpenRecording.
  ///
  /// In en, this message translates to:
  /// **'Open'**
  String get liveOpenRecording;

  /// No description provided for @liveRecordStop.
  ///
  /// In en, this message translates to:
  /// **'Stop recording'**
  String get liveRecordStop;

  /// No description provided for @liveRecordCancel.
  ///
  /// In en, this message translates to:
  /// **'Cancel'**
  String get liveRecordCancel;

  /// No description provided for @liveRecordStarting.
  ///
  /// In en, this message translates to:
  /// **'Starting…'**
  String get liveRecordStarting;

  /// No description provided for @liveRecordWaiting.
  ///
  /// In en, this message translates to:
  /// **'Waiting for video'**
  String get liveRecordWaiting;

  /// No description provided for @liveRecordingSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved to History'**
  String get liveRecordingSaved;

  /// No description provided for @liveRecordHint.
  ///
  /// In en, this message translates to:
  /// **'Silent video · Up to {minutes} min'**
  String liveRecordHint(int minutes);

  /// No description provided for @liveRecordingTime.
  ///
  /// In en, this message translates to:
  /// **'Recording · {time}'**
  String liveRecordingTime(String time);

  /// No description provided for @liveTileDetection.
  ///
  /// In en, this message translates to:
  /// **'Detection'**
  String get liveTileDetection;

  /// No description provided for @liveTileSiren.
  ///
  /// In en, this message translates to:
  /// **'Siren'**
  String get liveTileSiren;

  /// No description provided for @liveTileRecording.
  ///
  /// In en, this message translates to:
  /// **'Hub recording'**
  String get liveTileRecording;

  /// No description provided for @liveTileRecordingPhone.
  ///
  /// In en, this message translates to:
  /// **'Phone recording'**
  String get liveTileRecordingPhone;

  /// No description provided for @liveTileRecordingComputer.
  ///
  /// In en, this message translates to:
  /// **'Computer recording'**
  String get liveTileRecordingComputer;

  /// No description provided for @liveTileCloud.
  ///
  /// In en, this message translates to:
  /// **'Cloud recording'**
  String get liveTileCloud;

  /// No description provided for @liveTileAlerts.
  ///
  /// In en, this message translates to:
  /// **'Alerts'**
  String get liveTileAlerts;

  /// The Alerts tile's value while this camera is snoozed
  ///
  /// In en, this message translates to:
  /// **'Until {time}'**
  String liveTileAlertsUntil(String time);

  /// No description provided for @liveTileControls.
  ///
  /// In en, this message translates to:
  /// **'Controls'**
  String get liveTileControls;

  /// No description provided for @liveShare.
  ///
  /// In en, this message translates to:
  /// **'Share'**
  String get liveShare;

  /// No description provided for @liveShareHint.
  ///
  /// In en, this message translates to:
  /// **'Invite someone to this camera'**
  String get liveShareHint;

  /// No description provided for @liveSettings.
  ///
  /// In en, this message translates to:
  /// **'All settings'**
  String get liveSettings;

  /// No description provided for @liveSettingsHint.
  ///
  /// In en, this message translates to:
  /// **'Name, groups, alerts and more'**
  String get liveSettingsHint;

  /// No description provided for @liveSheetMore.
  ///
  /// In en, this message translates to:
  /// **'More settings'**
  String get liveSheetMore;

  /// No description provided for @liveAlertsFromCamera.
  ///
  /// In en, this message translates to:
  /// **'Alerts from this camera'**
  String get liveAlertsFromCamera;

  /// No description provided for @liveCloudNone.
  ///
  /// In en, this message translates to:
  /// **'No plan for this camera'**
  String get liveCloudNone;

  /// No description provided for @liveCloudChoose.
  ///
  /// In en, this message translates to:
  /// **'Choose a plan'**
  String get liveCloudChoose;

  /// No description provided for @liveCloudChange.
  ///
  /// In en, this message translates to:
  /// **'Change plan'**
  String get liveCloudChange;

  /// No description provided for @liveCloudKeeps.
  ///
  /// In en, this message translates to:
  /// **'Clips kept {count, plural, =1{1 day} other{{count} days}}'**
  String liveCloudKeeps(int count);

  /// No description provided for @liveIsLive.
  ///
  /// In en, this message translates to:
  /// **'{camera} is live'**
  String liveIsLive(String camera);

  /// Cameras tab button and page: several cameras live at once, sound off (ADR 0047)
  ///
  /// In en, this message translates to:
  /// **'Live grid'**
  String get liveGridTitle;

  /// Under the grid's title
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera · Sound off} other{{count} cameras · Sound off}}'**
  String liveGridCount(int count);

  /// Button and tooltip: choose which cameras are in the grid, and their order
  ///
  /// In en, this message translates to:
  /// **'Pick cameras'**
  String get liveGridPick;

  /// No description provided for @liveGridPickTitle.
  ///
  /// In en, this message translates to:
  /// **'Grid cameras'**
  String get liveGridPickTitle;

  /// No description provided for @liveGridPickHelper.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Up to 1 camera} other{Up to {count} cameras}}'**
  String liveGridPickHelper(int count);

  /// No description provided for @liveGridInGrid.
  ///
  /// In en, this message translates to:
  /// **'In the grid'**
  String get liveGridInGrid;

  /// No description provided for @liveGridOthers.
  ///
  /// In en, this message translates to:
  /// **'Other cameras'**
  String get liveGridOthers;

  /// Semantics of a camera's handle in the picker
  ///
  /// In en, this message translates to:
  /// **'Drag to move'**
  String get liveGridMove;

  /// No description provided for @liveGridEmpty.
  ///
  /// In en, this message translates to:
  /// **'No cameras yet'**
  String get liveGridEmpty;

  /// No description provided for @liveGridHint.
  ///
  /// In en, this message translates to:
  /// **'Tap a camera to open it'**
  String get liveGridHint;

  /// A tile's state, read out after the camera's name
  ///
  /// In en, this message translates to:
  /// **'Live'**
  String get liveGridLive;

  /// No description provided for @liveGridOffline.
  ///
  /// In en, this message translates to:
  /// **'Offline'**
  String get liveGridOffline;

  /// No description provided for @liveGridNoVideo.
  ///
  /// In en, this message translates to:
  /// **'No video'**
  String get liveGridNoVideo;

  /// No description provided for @liveGridLiveOff.
  ///
  /// In en, this message translates to:
  /// **'Live view off'**
  String get liveGridLiveOff;

  /// No description provided for @liveGridNotShared.
  ///
  /// In en, this message translates to:
  /// **'Not shared'**
  String get liveGridNotShared;

  /// No description provided for @liveGridRelayLimit.
  ///
  /// In en, this message translates to:
  /// **'Relay limit'**
  String get liveGridRelayLimit;

  /// No description provided for @liveGridHeld.
  ///
  /// In en, this message translates to:
  /// **'Paused'**
  String get liveGridHeld;

  /// Away over Camstead's metered relay: only the first tile plays until Play all
  ///
  /// In en, this message translates to:
  /// **'Uses relay data'**
  String get liveGridRelayTitle;

  /// No description provided for @liveGridRelayHelper.
  ///
  /// In en, this message translates to:
  /// **'Each camera adds to it'**
  String get liveGridRelayHelper;

  /// No description provided for @liveGridRelayAll.
  ///
  /// In en, this message translates to:
  /// **'Play all'**
  String get liveGridRelayAll;

  /// No description provided for @localAiTitle.
  ///
  /// In en, this message translates to:
  /// **'AI on this hub'**
  String get localAiTitle;

  /// No description provided for @localAiTitlePhone.
  ///
  /// In en, this message translates to:
  /// **'AI on this phone'**
  String get localAiTitlePhone;

  /// The local AI's name in Phone only on a computer (Use as hub off); a computer that is the home's hub says AI on this hub
  ///
  /// In en, this message translates to:
  /// **'AI on this computer'**
  String get localAiTitleComputer;

  /// No description provided for @localAiRowHint.
  ///
  /// In en, this message translates to:
  /// **'Free, nothing leaves home'**
  String get localAiRowHint;

  /// No description provided for @localAiNotice.
  ///
  /// In en, this message translates to:
  /// **'Runs on the hub, nothing leaves home'**
  String get localAiNotice;

  /// No description provided for @localAiNoticePhone.
  ///
  /// In en, this message translates to:
  /// **'Runs on this phone, nothing leaves it'**
  String get localAiNoticePhone;

  /// No description provided for @localAiNoticeComputer.
  ///
  /// In en, this message translates to:
  /// **'Runs on this computer, nothing leaves it'**
  String get localAiNoticeComputer;

  /// No description provided for @localAiOwnerOnly.
  ///
  /// In en, this message translates to:
  /// **'Only the owner can change this'**
  String get localAiOwnerOnly;

  /// No description provided for @localAiDetection.
  ///
  /// In en, this message translates to:
  /// **'People, vehicles, pets'**
  String get localAiDetection;

  /// No description provided for @localAiDetectionHint.
  ///
  /// In en, this message translates to:
  /// **'Works on any camera'**
  String get localAiDetectionHint;

  /// No description provided for @localAiSearch.
  ///
  /// In en, this message translates to:
  /// **'Smart search'**
  String get localAiSearch;

  /// No description provided for @localAiSearchHint.
  ///
  /// In en, this message translates to:
  /// **'Find events by what they show'**
  String get localAiSearchHint;

  /// No description provided for @localAiCaptions.
  ///
  /// In en, this message translates to:
  /// **'Captions'**
  String get localAiCaptions;

  /// No description provided for @localAiCaptionsHint.
  ///
  /// In en, this message translates to:
  /// **'A line about each event'**
  String get localAiCaptionsHint;

  /// No description provided for @localAiSize.
  ///
  /// In en, this message translates to:
  /// **'{size} download'**
  String localAiSize(String size);

  /// No description provided for @localAiDownloading.
  ///
  /// In en, this message translates to:
  /// **'Downloading {percent}%'**
  String localAiDownloading(int percent);

  /// No description provided for @localAiReady.
  ///
  /// In en, this message translates to:
  /// **'Ready'**
  String get localAiReady;

  /// No description provided for @localAiFailed.
  ///
  /// In en, this message translates to:
  /// **'Download failed'**
  String get localAiFailed;

  /// No description provided for @localAiNeedsBiggerHub.
  ///
  /// In en, this message translates to:
  /// **'Needs a bigger hub'**
  String get localAiNeedsBiggerHub;

  /// No description provided for @localAiThisHub.
  ///
  /// In en, this message translates to:
  /// **'This hub'**
  String get localAiThisHub;

  /// No description provided for @localAiTierDesktop.
  ///
  /// In en, this message translates to:
  /// **'A computer'**
  String get localAiTierDesktop;

  /// No description provided for @localAiTierSmall.
  ///
  /// In en, this message translates to:
  /// **'A small computer'**
  String get localAiTierSmall;

  /// No description provided for @localAiTierPhone.
  ///
  /// In en, this message translates to:
  /// **'A phone'**
  String get localAiTierPhone;

  /// No description provided for @localAiTierOff.
  ///
  /// In en, this message translates to:
  /// **'Too little memory'**
  String get localAiTierOff;

  /// No description provided for @localAiMachine.
  ///
  /// In en, this message translates to:
  /// **'{cores} cores · {memory}'**
  String localAiMachine(int cores, String memory);

  /// No description provided for @localAiLooked.
  ///
  /// In en, this message translates to:
  /// **'{count} pictures checked'**
  String localAiLooked(int count);

  /// name: the local AI's name (AI on this hub, AI on this computer)
  ///
  /// In en, this message translates to:
  /// **'{name} is off'**
  String localAiOff(String name);

  /// No description provided for @localAiOffHint.
  ///
  /// In en, this message translates to:
  /// **'It needs 1.5 GB of memory'**
  String get localAiOffHint;

  /// No description provided for @localAiCameraTitle.
  ///
  /// In en, this message translates to:
  /// **'Hub AI'**
  String get localAiCameraTitle;

  /// No description provided for @localAiCameraRowHint.
  ///
  /// In en, this message translates to:
  /// **'People, vehicles and pets'**
  String get localAiCameraRowHint;

  /// No description provided for @localAiCameraSwitch.
  ///
  /// In en, this message translates to:
  /// **'Use hub AI'**
  String get localAiCameraSwitch;

  /// No description provided for @localAiCameraSwitchHint.
  ///
  /// In en, this message translates to:
  /// **'The hub looks at this camera'**
  String get localAiCameraSwitchHint;

  /// No description provided for @localAiCameraNote.
  ///
  /// In en, this message translates to:
  /// **'Works while {name} is on'**
  String localAiCameraNote(String name);

  /// No description provided for @localAiCameraUpdateHub.
  ///
  /// In en, this message translates to:
  /// **'Update your hub first'**
  String get localAiCameraUpdateHub;

  /// No description provided for @localAiCameraSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get localAiCameraSaved;

  /// No description provided for @localAiActivityTaskOn.
  ///
  /// In en, this message translates to:
  /// **'Turned on {task}'**
  String localAiActivityTaskOn(String task);

  /// No description provided for @localAiActivityTaskOff.
  ///
  /// In en, this message translates to:
  /// **'Turned off {task}'**
  String localAiActivityTaskOff(String task);

  /// No description provided for @localAiActivityCameraOn.
  ///
  /// In en, this message translates to:
  /// **'Hub AI on for {subject}'**
  String localAiActivityCameraOn(String subject);

  /// No description provided for @localAiActivityCameraOff.
  ///
  /// In en, this message translates to:
  /// **'Hub AI off for {subject}'**
  String localAiActivityCameraOff(String subject);

  /// No description provided for @localAiDescribeTitle.
  ///
  /// In en, this message translates to:
  /// **'Cloud AI describes'**
  String get localAiDescribeTitle;

  /// No description provided for @localAiDescribeEverything.
  ///
  /// In en, this message translates to:
  /// **'Everything'**
  String get localAiDescribeEverything;

  /// No description provided for @localAiDescribeVehicles.
  ///
  /// In en, this message translates to:
  /// **'People, pets and vehicles'**
  String get localAiDescribeVehicles;

  /// No description provided for @localAiDescribePeople.
  ///
  /// In en, this message translates to:
  /// **'People and pets'**
  String get localAiDescribePeople;

  /// No description provided for @localAiDescribeNote.
  ///
  /// In en, this message translates to:
  /// **'Rings and packages always count'**
  String get localAiDescribeNote;

  /// No description provided for @lockOfferTitle.
  ///
  /// In en, this message translates to:
  /// **'Lock Camstead?'**
  String get lockOfferTitle;

  /// No description provided for @lockOfferHelper.
  ///
  /// In en, this message translates to:
  /// **'A PIN keeps your cameras private'**
  String get lockOfferHelper;

  /// No description provided for @lockOfferHelperBiometric.
  ///
  /// In en, this message translates to:
  /// **'{method} or a PIN keeps your cameras private'**
  String lockOfferHelperBiometric(String method);

  /// No description provided for @lockOfferOn.
  ///
  /// In en, this message translates to:
  /// **'Turn on'**
  String get lockOfferOn;

  /// No description provided for @lockOfferLater.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get lockOfferLater;

  /// No description provided for @lockOfferSettings.
  ///
  /// In en, this message translates to:
  /// **'Change it any time in Settings'**
  String get lockOfferSettings;

  /// No description provided for @lockTitle.
  ///
  /// In en, this message translates to:
  /// **'App lock'**
  String get lockTitle;

  /// No description provided for @lockUnlockSection.
  ///
  /// In en, this message translates to:
  /// **'Unlock'**
  String get lockUnlockSection;

  /// No description provided for @lockMethod.
  ///
  /// In en, this message translates to:
  /// **'Unlock with'**
  String get lockMethod;

  /// No description provided for @lockMethodPin.
  ///
  /// In en, this message translates to:
  /// **'PIN'**
  String get lockMethodPin;

  /// No description provided for @lockMethodPattern.
  ///
  /// In en, this message translates to:
  /// **'Pattern'**
  String get lockMethodPattern;

  /// No description provided for @lockChangePin.
  ///
  /// In en, this message translates to:
  /// **'Change PIN'**
  String get lockChangePin;

  /// No description provided for @lockChangePattern.
  ///
  /// In en, this message translates to:
  /// **'Change pattern'**
  String get lockChangePattern;

  /// No description provided for @lockUseFaceId.
  ///
  /// In en, this message translates to:
  /// **'Use Face ID'**
  String get lockUseFaceId;

  /// No description provided for @lockUseTouchId.
  ///
  /// In en, this message translates to:
  /// **'Use Touch ID'**
  String get lockUseTouchId;

  /// No description provided for @lockUseFingerprint.
  ///
  /// In en, this message translates to:
  /// **'Use fingerprint'**
  String get lockUseFingerprint;

  /// No description provided for @lockUseFace.
  ///
  /// In en, this message translates to:
  /// **'Use face unlock'**
  String get lockUseFace;

  /// No description provided for @lockUseBiometrics.
  ///
  /// In en, this message translates to:
  /// **'Use biometrics'**
  String get lockUseBiometrics;

  /// ADR 0109: the app lock switch on Windows (its face, finger or PIN)
  ///
  /// In en, this message translates to:
  /// **'Use Windows Hello'**
  String get lockUseWindowsHello;

  /// No description provided for @lockAfter.
  ///
  /// In en, this message translates to:
  /// **'Lock after'**
  String get lockAfter;

  /// No description provided for @lockAfterImmediately.
  ///
  /// In en, this message translates to:
  /// **'Immediately'**
  String get lockAfterImmediately;

  /// No description provided for @lockAfterMinutes.
  ///
  /// In en, this message translates to:
  /// **'{n, plural, =1{1 minute} other{{n} minutes}}'**
  String lockAfterMinutes(int n);

  /// No description provided for @lockAfterHour.
  ///
  /// In en, this message translates to:
  /// **'1 hour'**
  String get lockAfterHour;

  /// No description provided for @lockPrivacySection.
  ///
  /// In en, this message translates to:
  /// **'Privacy'**
  String get lockPrivacySection;

  /// No description provided for @lockHideInSwitcher.
  ///
  /// In en, this message translates to:
  /// **'Hide in app switcher'**
  String get lockHideInSwitcher;

  /// No description provided for @lockHidePictures.
  ///
  /// In en, this message translates to:
  /// **'Hide pictures on the lock screen'**
  String get lockHidePictures;

  /// No description provided for @lockSecureFootnote.
  ///
  /// In en, this message translates to:
  /// **'Hiding also blocks screenshots of Camstead.'**
  String get lockSecureFootnote;

  /// No description provided for @lockOffFootnote.
  ///
  /// In en, this message translates to:
  /// **'Locks Camstead on this device only.'**
  String get lockOffFootnote;

  /// No description provided for @lockForgotFootnote.
  ///
  /// In en, this message translates to:
  /// **'If you forget it, you\'ll start over.'**
  String get lockForgotFootnote;

  /// No description provided for @lockEnterPin.
  ///
  /// In en, this message translates to:
  /// **'Enter your PIN'**
  String get lockEnterPin;

  /// No description provided for @lockDrawPattern.
  ///
  /// In en, this message translates to:
  /// **'Draw your pattern'**
  String get lockDrawPattern;

  /// No description provided for @lockEnterCurrentPin.
  ///
  /// In en, this message translates to:
  /// **'Enter current PIN'**
  String get lockEnterCurrentPin;

  /// No description provided for @lockDrawCurrentPattern.
  ///
  /// In en, this message translates to:
  /// **'Draw current pattern'**
  String get lockDrawCurrentPattern;

  /// No description provided for @lockChoosePin.
  ///
  /// In en, this message translates to:
  /// **'Choose a PIN'**
  String get lockChoosePin;

  /// No description provided for @lockConfirmPin.
  ///
  /// In en, this message translates to:
  /// **'Confirm your PIN'**
  String get lockConfirmPin;

  /// No description provided for @lockChoosePattern.
  ///
  /// In en, this message translates to:
  /// **'Draw a pattern'**
  String get lockChoosePattern;

  /// No description provided for @lockConfirmPattern.
  ///
  /// In en, this message translates to:
  /// **'Draw it again'**
  String get lockConfirmPattern;

  /// No description provided for @lockPinHint.
  ///
  /// In en, this message translates to:
  /// **'4 to 6 digits'**
  String get lockPinHint;

  /// No description provided for @lockPatternHint.
  ///
  /// In en, this message translates to:
  /// **'Join at least 4 dots'**
  String get lockPatternHint;

  /// No description provided for @lockMismatch.
  ///
  /// In en, this message translates to:
  /// **'Didn\'t match. Try again.'**
  String get lockMismatch;

  /// No description provided for @lockWrongPin.
  ///
  /// In en, this message translates to:
  /// **'Wrong PIN'**
  String get lockWrongPin;

  /// No description provided for @lockWrongPattern.
  ///
  /// In en, this message translates to:
  /// **'Wrong pattern'**
  String get lockWrongPattern;

  /// No description provided for @lockTryAgainIn.
  ///
  /// In en, this message translates to:
  /// **'Try again in {time}'**
  String lockTryAgainIn(String time);

  /// No description provided for @lockNext.
  ///
  /// In en, this message translates to:
  /// **'Next'**
  String get lockNext;

  /// No description provided for @lockDelete.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get lockDelete;

  /// No description provided for @lockPatternPad.
  ///
  /// In en, this message translates to:
  /// **'Pattern'**
  String get lockPatternPad;

  /// No description provided for @lockForgot.
  ///
  /// In en, this message translates to:
  /// **'Forgot it?'**
  String get lockForgot;

  /// No description provided for @lockForgotTitle.
  ///
  /// In en, this message translates to:
  /// **'Start over?'**
  String get lockForgotTitle;

  /// No description provided for @lockForgotHelper.
  ///
  /// In en, this message translates to:
  /// **'You\'ll pair your hubs again.'**
  String get lockForgotHelper;

  /// Forgot the lock, with the hub inside the app: it is erased with its cameras
  ///
  /// In en, this message translates to:
  /// **'This phone\'s cameras are removed.'**
  String get lockForgotHelperPhone;

  /// No description provided for @lockForgotConfirm.
  ///
  /// In en, this message translates to:
  /// **'Start over'**
  String get lockForgotConfirm;

  /// No description provided for @lockBiometricsReason.
  ///
  /// In en, this message translates to:
  /// **'Unlock Camstead'**
  String get lockBiometricsReason;

  /// No description provided for @lockLocked.
  ///
  /// In en, this message translates to:
  /// **'Camstead is locked'**
  String get lockLocked;

  /// ADR 0060: a camera whose keys come from its maker's cloud (Xiaomi, eufy). The brand's form asks for the maker account's email (an email keyboard) instead of a camera user
  ///
  /// In en, this message translates to:
  /// **'{maker} account'**
  String makerCloudEmail(String maker);

  /// ADR 0060: the maker account's password field (Xiaomi, eufy), kept on the hub like a camera password
  ///
  /// In en, this message translates to:
  /// **'Account password'**
  String get makerCloudPassword;

  /// ADR 0060: the opt-in switch, off by default. On, the hub signs in to the maker's account to get the camera's keys; the camera can't connect without them
  ///
  /// In en, this message translates to:
  /// **'Uses {maker}\'s servers to connect'**
  String makerCloudSwitch(String maker);

  /// Under the opt-in switch: only keys come from the maker's servers; the camera's video and sound go straight to the hub on the home network
  ///
  /// In en, this message translates to:
  /// **'Video and sound stay at home'**
  String get makerCloudSwitchHelper;

  /// Under the opt-in switch: the owner tapped Add with it off (nothing was sent)
  ///
  /// In en, this message translates to:
  /// **'Turn this on to add it'**
  String get makerCloudSwitchOff;

  /// The maker account's email or password was left empty
  ///
  /// In en, this message translates to:
  /// **'Enter the account\'s email and password'**
  String get makerCloudNoAccount;

  /// Adding failed because the maker's servers (where the camera's keys come from) didn't answer; try again later
  ///
  /// In en, this message translates to:
  /// **'{maker}\'s servers didn\'t answer'**
  String makerCloudDown(String maker);

  /// The maker's login asked for a captcha, which Camstead can't show: try again later
  ///
  /// In en, this message translates to:
  /// **'{maker} wants a captcha. Try later'**
  String makerCloudCaptcha(String maker);

  /// The maker account signed in, but none of its cameras has the address typed
  ///
  /// In en, this message translates to:
  /// **'No camera at this address in that account'**
  String get makerCloudNotInAccount;

  /// The maker's servers refused the account's email or password (not tried again for 30 minutes with the same password)
  ///
  /// In en, this message translates to:
  /// **'{maker} refused this login'**
  String makerCloudRefused(String maker);

  /// The maker's login sent a code to the owner's email or phone: the form asks for it
  ///
  /// In en, this message translates to:
  /// **'Enter the code'**
  String get makerCloudCodeTitle;

  /// Under makerCloudCodeTitle: where the code went, masked by the maker (s***@example.com)
  ///
  /// In en, this message translates to:
  /// **'{maker} sent it to {sentTo}'**
  String makerCloudCodeSent(String maker, String sentTo);

  /// The field for the maker's code
  ///
  /// In en, this message translates to:
  /// **'Code'**
  String get makerCloudCode;

  /// The maker refused the code typed; another can be typed
  ///
  /// In en, this message translates to:
  /// **'That code didn\'t work'**
  String get makerCloudCodeWrong;

  /// Add was tapped with the code field empty
  ///
  /// In en, this message translates to:
  /// **'Type the code it sent'**
  String get makerCloudCodeEmpty;

  /// Privacy masks: the camera's picture is being taken again after a save (spoken by screen readers)
  ///
  /// In en, this message translates to:
  /// **'Updating the picture'**
  String get masksUpdating;

  /// ADR 0063: Add camera → Matter: the form's headline. The code is the one the camera's other app (Apple Home, Google Home, SmartThings) shows when the owner shares the camera
  ///
  /// In en, this message translates to:
  /// **'Enter the setup code'**
  String get matterTitle;

  /// The one helper line under matterTitle: in the camera's other app, share it with another app (that opens a window and shows a new code)
  ///
  /// In en, this message translates to:
  /// **'Share it from your other app first'**
  String get matterSetup;

  /// The setup code's field: 11 digits, or the QR code's text after a scan
  ///
  /// In en, this message translates to:
  /// **'Setup code'**
  String get matterCode;

  /// Placeholder in the setup code's field
  ///
  /// In en, this message translates to:
  /// **'11 digits'**
  String get matterCodeHint;

  /// Button: scan the QR code the other app shows
  ///
  /// In en, this message translates to:
  /// **'Scan code'**
  String get matterScan;

  /// In the setup code's field once a QR code was scanned (its text isn't shown)
  ///
  /// In en, this message translates to:
  /// **'QR code scanned'**
  String get matterScanned;

  /// Over the scanner's box when the phone's camera can't scan
  ///
  /// In en, this message translates to:
  /// **'Type the 11 digits instead'**
  String get matterScanInstead;

  /// The camera's IP address field. Left empty, the hub looks for the camera on the home network
  ///
  /// In en, this message translates to:
  /// **'Address (optional)'**
  String get matterAddress;

  /// Button: add the Matter camera with this code
  ///
  /// In en, this message translates to:
  /// **'Add'**
  String get matterAdd;

  /// While the hub joins the Matter camera as another admin (commissioning)
  ///
  /// In en, this message translates to:
  /// **'Joining the camera'**
  String get matterAdding;

  /// The code isn't 11 or 21 digits, or a Matter QR code, or its check digit is wrong (hub 400)
  ///
  /// In en, this message translates to:
  /// **'Check the code\'s digits'**
  String get matterBadCode;

  /// PASE failed: a wrong code, or the camera's window closed (hub camera_auth_failed)
  ///
  /// In en, this message translates to:
  /// **'The camera refused this code'**
  String get matterRefused;

  /// The hub found no Matter camera with this code (not on the home network, or its window closed) (hub camera_offline)
  ///
  /// In en, this message translates to:
  /// **'No camera found. Share it again'**
  String get matterNotFound;

  /// The device joined but has no camera (hub unsupported); the hub left it again
  ///
  /// In en, this message translates to:
  /// **'This Matter device isn\'t a camera'**
  String get matterNotCamera;

  /// ADR 0102: Add camera → Matter on iOS: the headline. Apple's own Matter setup (MatterSupport) finds or scans the camera, as App Store guideline 2.5.17 asks
  ///
  /// In en, this message translates to:
  /// **'Pair with Apple'**
  String get matterAppleTitle;

  /// The one helper line under matterAppleTitle: Apple's sheet lists Matter accessories already set up on this iPhone, or scans a new camera's code
  ///
  /// In en, this message translates to:
  /// **'Apple\'s setup finds or scans the camera'**
  String get matterAppleSetup;

  /// Button: opens Apple's Matter setup sheet
  ///
  /// In en, this message translates to:
  /// **'Start pairing'**
  String get matterApplePair;

  /// Instead of matterAppleSetup on an iPhone below iOS 16.1 (no MatterSupport); no button
  ///
  /// In en, this message translates to:
  /// **'Matter needs iOS 16.1 or later'**
  String get matterAppleOld;

  /// ADR 0102: instead of matterAppleSetup in Phone only on iOS, no button. The hub inside the iPhone app has no Matter until its Matter code is certified (App Store guideline 2.5.17); a paired hub pairs Matter cameras through Apple's sheet
  ///
  /// In en, this message translates to:
  /// **'Matter needs a hub on iPhone'**
  String get matterAppleNeedsHub;

  /// Instead of matterAppleSetup when Apple's framework says it can't run on this device; no button
  ///
  /// In en, this message translates to:
  /// **'This device can\'t pair Matter'**
  String get matterAppleUnavailable;

  /// Apple's sheet ended before the camera was added (an error from Apple's framework)
  ///
  /// In en, this message translates to:
  /// **'Apple\'s setup stopped. Try again'**
  String get matterAppleStopped;

  /// The add was sent from Apple's sheet and no answer came: it may have worked, so it isn't sent again; the camera list shows
  ///
  /// In en, this message translates to:
  /// **'No answer. Check your cameras'**
  String get matterNoAnswer;

  /// Button: save a video or picture to the phone's Photos / gallery
  ///
  /// In en, this message translates to:
  /// **'Download'**
  String get mediaSaveDownload;

  /// No description provided for @mediaSaveSavedPhotos.
  ///
  /// In en, this message translates to:
  /// **'Saved to Photos'**
  String get mediaSaveSavedPhotos;

  /// No description provided for @mediaSaveSavedGallery.
  ///
  /// In en, this message translates to:
  /// **'Saved to Gallery'**
  String get mediaSaveSavedGallery;

  /// ADR 0109: toast on a computer after Save as wrote the file where the person chose
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get mediaSaveSavedFile;

  /// Toast: the phone refused access to the gallery; an action opens Settings
  ///
  /// In en, this message translates to:
  /// **'Allow Camstead to add to Photos'**
  String get mediaSaveDenied;

  /// No description provided for @mediaSaveSettings.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get mediaSaveSettings;

  /// No description provided for @mediaSaveNoSpace.
  ///
  /// In en, this message translates to:
  /// **'Not enough space on this device'**
  String get mediaSaveNoSpace;

  /// No description provided for @mediaSaveUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This device can\'t keep this file'**
  String get mediaSaveUnsupported;

  /// No description provided for @mediaSaveFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t download it'**
  String get mediaSaveFailed;

  /// No description provided for @mediaSaveShare.
  ///
  /// In en, this message translates to:
  /// **'Share'**
  String get mediaSaveShare;

  /// Add camera, a camera that takes no login (a GoPro on the hub's USB or its own Wi-Fi, ADR 0091; a Creality K2 printer's camera, ADR 0093): the one line under its address, in place of the user and password fields
  ///
  /// In en, this message translates to:
  /// **'No login needed'**
  String get moreSourcesNoLogin;

  /// Add camera → Roborock → Sign in (ADR 0094): the optional field for the vacuum camera's pattern password, typed as the digits 1 to 9 its line passes through on the Roborock app's grid; it replaces the account password field (Roborock signs in with an emailed code)
  ///
  /// In en, this message translates to:
  /// **'Camera pattern'**
  String get moreSourcesPattern;

  /// Under the camera pattern field: leave it empty when the owner set no pattern in the Roborock app
  ///
  /// In en, this message translates to:
  /// **'Its digits, if you drew one'**
  String get moreSourcesPatternHelper;

  /// Cameras screen, Phone only: no camera answers, so the phone is most likely off the home Wi-Fi (ADR 0048)
  ///
  /// In en, this message translates to:
  /// **'Away from home?'**
  String get networkAwayTitle;

  /// Under networkAwayTitle on Cameras, and under Out of reach in live view: in Phone only, watching away from home is not available without a hub (the owner, 2026-10-18)
  ///
  /// In en, this message translates to:
  /// **'Live view away needs a hub'**
  String get networkAwayHelper;

  /// Tooltip of the info button after the away line: it opens the needs-a-hub sheet
  ///
  /// In en, this message translates to:
  /// **'Watch from anywhere'**
  String get networkAwayInfo;

  /// A camera's tile and live view in Phone only when this phone can't reach it (instead of Offline)
  ///
  /// In en, this message translates to:
  /// **'Out of reach'**
  String get networkOutOfReach;

  /// No description provided for @networkHubOnlyAway.
  ///
  /// In en, this message translates to:
  /// **'Without a hub, cameras work only on your Wi-Fi.'**
  String get networkHubOnlyAway;

  /// ADR 0064, Add camera → Google Nest: the field for the owner's Device Access project id (a UUID the Device Access console shows)
  ///
  /// In en, this message translates to:
  /// **'Project ID'**
  String get oauthProject;

  /// The owner's own OAuth client's id (….apps.googleusercontent.com), from their Google Cloud project
  ///
  /// In en, this message translates to:
  /// **'Client ID'**
  String get oauthClientId;

  /// The OAuth client's secret, typed once; the hub keeps it sealed with the refresh token
  ///
  /// In en, this message translates to:
  /// **'Client secret'**
  String get oauthClientSecret;

  /// The owner's Pub/Sub pull subscription for the project's events (projects/…/subscriptions/…)
  ///
  /// In en, this message translates to:
  /// **'Subscription'**
  String get oauthSubscription;

  /// Hint inside the subscription field: the shape of its full name. Not translated in other languages
  ///
  /// In en, this message translates to:
  /// **'projects/id/subscriptions/name'**
  String get oauthSubscriptionHint;

  /// Button under the Google Nest form: the hub then names Google's consent page
  ///
  /// In en, this message translates to:
  /// **'Continue'**
  String get oauthContinue;

  /// The project id field is empty
  ///
  /// In en, this message translates to:
  /// **'Enter the project ID'**
  String get oauthProjectMissing;

  /// The client id field is empty
  ///
  /// In en, this message translates to:
  /// **'Enter the client ID'**
  String get oauthClientMissing;

  /// The client secret field is empty
  ///
  /// In en, this message translates to:
  /// **'Enter the client secret'**
  String get oauthSecretMissing;

  /// The subscription isn't a full name (projects/…/subscriptions/…)
  ///
  /// In en, this message translates to:
  /// **'Use the full subscription name'**
  String get oauthSubscriptionInvalid;

  /// Google refused the OAuth client (hub error camera_auth_failed on the Nest form)
  ///
  /// In en, this message translates to:
  /// **'Client ID or secret is wrong'**
  String get oauthClientRefused;

  /// The consent step's headline: open Google's page in the browser and allow the hub
  ///
  /// In en, this message translates to:
  /// **'Allow access on Google'**
  String get oauthConsentTitle;

  /// Under oauthConsentTitle: after allowing, Google shows www.google.com with a code in its address; one line
  ///
  /// In en, this message translates to:
  /// **'Then copy the page\'s address and paste it'**
  String get oauthConsentLine;

  /// Button: opens Google's consent page in the phone's browser
  ///
  /// In en, this message translates to:
  /// **'Open Google'**
  String get oauthOpen;

  /// The field for the address the browser ended on (https://www.google.com/?…code=…)
  ///
  /// In en, this message translates to:
  /// **'Page address'**
  String get oauthAddress;

  /// Button in the address field: pastes the copied address
  ///
  /// In en, this message translates to:
  /// **'Paste'**
  String get oauthPaste;

  /// The address field is empty
  ///
  /// In en, this message translates to:
  /// **'Paste the page\'s address'**
  String get oauthAddressMissing;

  /// Google refused the pasted address's code (used, expired, or another page's): open Google again
  ///
  /// In en, this message translates to:
  /// **'That address didn\'t work'**
  String get oauthCodeWrong;

  /// Cameras home: the setup guide's card for a new home (3 steps, each ticked from the real state)
  ///
  /// In en, this message translates to:
  /// **'Finish setting up'**
  String get onboardingGuideTitle;

  /// The setup guide card's title once every step is ticked, when Settings opened it
  ///
  /// In en, this message translates to:
  /// **'You\'re set up'**
  String get onboardingGuideDone;

  /// Setup guide card, under its title
  ///
  /// In en, this message translates to:
  /// **'{done} of {total} done'**
  String onboardingGuideProgress(int done, int total);

  /// Setup guide step: done once the home has a camera
  ///
  /// In en, this message translates to:
  /// **'Add a camera'**
  String get onboardingStepCamera;

  /// Setup guide step: done once the phone allows alerts and a camera can alert: the home is in Away, or one alerts at Home too
  ///
  /// In en, this message translates to:
  /// **'Turn on alerts'**
  String get onboardingStepAlerts;

  /// Setup guide step: done once the hub can be reached away from home
  ///
  /// In en, this message translates to:
  /// **'Watch away from home'**
  String get onboardingStepAway;

  /// Setup guide step in Phone only: a hub that stays home (an old phone or a computer)
  ///
  /// In en, this message translates to:
  /// **'Keep a hub on'**
  String get onboardingStepHubOn;

  /// No description provided for @onboardingStepHubOnHelper.
  ///
  /// In en, this message translates to:
  /// **'Old phone or computer'**
  String get onboardingStepHubOnHelper;

  /// Setup guide step on a computer: pair a phone to get alerts on it (opens the QR code)
  ///
  /// In en, this message translates to:
  /// **'Alerts on your phone'**
  String get onboardingStepPhoneAlerts;

  /// Setup guide card: the menu button's label for screen readers
  ///
  /// In en, this message translates to:
  /// **'More'**
  String get onboardingMore;

  /// Setup guide menu: hides the card for 3 days
  ///
  /// In en, this message translates to:
  /// **'Hide for now'**
  String get onboardingHideForNow;

  /// No description provided for @onboardingDontShow.
  ///
  /// In en, this message translates to:
  /// **'Don\'t show again'**
  String get onboardingDontShow;

  /// Settings: reopens the setup guide on Cameras home; its value is the progress
  ///
  /// In en, this message translates to:
  /// **'Setup guide'**
  String get onboardingSettingsRow;

  /// Toast when someone other than the owner taps Watch away from home
  ///
  /// In en, this message translates to:
  /// **'The owner turns this on'**
  String get onboardingAwayOwnerOnly;

  /// Alerts sheet, before the system's Allow notifications prompt: says why first
  ///
  /// In en, this message translates to:
  /// **'Know when someone comes'**
  String get onboardingAlertsTitle;

  /// No description provided for @onboardingAlertsHelper.
  ///
  /// In en, this message translates to:
  /// **'We\'ll ask your phone first'**
  String get onboardingAlertsHelper;

  /// Alerts sheet: a row saying Turn on also switches the home to Away, shown when nothing alerts at Home
  ///
  /// In en, this message translates to:
  /// **'Away turns alerts on'**
  String get onboardingAlertsAway;

  /// Alerts sheet: a row saying a test alert is sent once alerts are on
  ///
  /// In en, this message translates to:
  /// **'A test alert follows'**
  String get onboardingAlertsTest;

  /// No description provided for @onboardingAlertsTurnOn.
  ///
  /// In en, this message translates to:
  /// **'Turn on'**
  String get onboardingAlertsTurnOn;

  /// No description provided for @onboardingAlertsNotNow.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get onboardingAlertsNotNow;

  /// Alerts sheet when the phone refused alerts: they can only be turned on in its settings
  ///
  /// In en, this message translates to:
  /// **'Alerts are off'**
  String get onboardingAlertsBlockedTitle;

  /// No description provided for @onboardingAlertsBlockedHelper.
  ///
  /// In en, this message translates to:
  /// **'Turn them on in Settings'**
  String get onboardingAlertsBlockedHelper;

  /// No description provided for @onboardingAlertsOpenSettings.
  ///
  /// In en, this message translates to:
  /// **'Open settings'**
  String get onboardingAlertsOpenSettings;

  /// Alerts sheet once the phone allows alerts and the home is in Away
  ///
  /// In en, this message translates to:
  /// **'Alerts are on'**
  String get onboardingAlertsOnTitle;

  /// No description provided for @onboardingAlertsOnHelper.
  ///
  /// In en, this message translates to:
  /// **'Send one to try it'**
  String get onboardingAlertsOnHelper;

  /// Alerts sheet when the phone allows alerts but the hub has no cloud yet (Away from home not chosen): alerts reach phones only through it
  ///
  /// In en, this message translates to:
  /// **'One more step'**
  String get onboardingAlertsCloudTitle;

  /// Under onboardingAlertsCloudTitle; the button (onboardingAlertsTurnOn) opens Away from home
  ///
  /// In en, this message translates to:
  /// **'Alerts reach phones through the cloud'**
  String get onboardingAlertsCloudHelper;

  /// No description provided for @onboardingSendTest.
  ///
  /// In en, this message translates to:
  /// **'Send test'**
  String get onboardingSendTest;

  /// No description provided for @onboardingTestSent.
  ///
  /// In en, this message translates to:
  /// **'Test alert sent'**
  String get onboardingTestSent;

  /// Toast: the hub had no push address for this phone (it registers shortly after alerts are allowed)
  ///
  /// In en, this message translates to:
  /// **'Alerts can\'t reach this phone yet'**
  String get onboardingTestNotSent;

  /// The test alert's title on the phone (a notice the hub sends when asked)
  ///
  /// In en, this message translates to:
  /// **'Test alert'**
  String get onboardingTestTitle;

  /// No description provided for @onboardingTestBody.
  ///
  /// In en, this message translates to:
  /// **'Alerts reach this phone'**
  String get onboardingTestBody;

  /// Windows, before the hub adds its firewall rules: says why before Windows asks (UAC, which names Camstead: the app asks for itself)
  ///
  /// In en, this message translates to:
  /// **'Let phones reach this hub'**
  String get onboardingFirewallTitle;

  /// Windows next shows its administrator prompt (UAC) for Camstead itself (camstead.exe), not for a Windows tool
  ///
  /// In en, this message translates to:
  /// **'Windows asks to allow Camstead'**
  String get onboardingFirewallHelper;

  /// No description provided for @onboardingFirewallReason.
  ///
  /// In en, this message translates to:
  /// **'Phones at home watch through it'**
  String get onboardingFirewallReason;

  /// The rules are for Private networks only: on Wi-Fi that Windows has as Public, phones still can't reach the hub
  ///
  /// In en, this message translates to:
  /// **'Only on a Private network'**
  String get onboardingFirewallPrivate;

  /// macOS, before the system's Local Network prompt: says why first
  ///
  /// In en, this message translates to:
  /// **'Find your cameras'**
  String get onboardingLocalNetworkTitle;

  /// No description provided for @onboardingLocalNetworkHelper.
  ///
  /// In en, this message translates to:
  /// **'Your Mac will ask next'**
  String get onboardingLocalNetworkHelper;

  /// No description provided for @onboardingLocalNetworkReason.
  ///
  /// In en, this message translates to:
  /// **'Cameras and phones on your Wi-Fi'**
  String get onboardingLocalNetworkReason;

  /// macOS refused Local Network: how to turn it on in System Settings
  ///
  /// In en, this message translates to:
  /// **'Local network is off'**
  String get onboardingLocalNetworkOffTitle;

  /// No description provided for @onboardingLocalNetworkOffHelper.
  ///
  /// In en, this message translates to:
  /// **'Camstead can\'t see your cameras'**
  String get onboardingLocalNetworkOffHelper;

  /// No description provided for @onboardingLocalNetworkStep1.
  ///
  /// In en, this message translates to:
  /// **'Open System Settings'**
  String get onboardingLocalNetworkStep1;

  /// No description provided for @onboardingLocalNetworkStep2.
  ///
  /// In en, this message translates to:
  /// **'Privacy & Security'**
  String get onboardingLocalNetworkStep2;

  /// No description provided for @onboardingLocalNetworkStep3.
  ///
  /// In en, this message translates to:
  /// **'Local Network: turn on Camstead'**
  String get onboardingLocalNetworkStep3;

  /// macOS, Cameras with none found on the network: opens how to allow Local Network
  ///
  /// In en, this message translates to:
  /// **'Mac blocking it?'**
  String get onboardingLocalNetworkHelp;

  /// Settings → Alerts, top row: whether the system lets the app alert; a tap explains, then asks
  ///
  /// In en, this message translates to:
  /// **'Alerts on this phone'**
  String get onboardingAlertsHere;

  /// Settings → Alerts on a computer: whether the system lets the app alert
  ///
  /// In en, this message translates to:
  /// **'Alerts on this computer'**
  String get onboardingAlertsHereComputer;

  /// No description provided for @onboardingAlertsHelperComputer.
  ///
  /// In en, this message translates to:
  /// **'We\'ll ask your computer first'**
  String get onboardingAlertsHelperComputer;

  /// No description provided for @onboardingAlertsOnComputer.
  ///
  /// In en, this message translates to:
  /// **'They show while Camstead runs'**
  String get onboardingAlertsOnComputer;

  /// Settings → Hub → People: phones that scanned the hub's code and wait for an owner or admin (ADR 0107); also the screen's title
  ///
  /// In en, this message translates to:
  /// **'Requests'**
  String get pairRequestsTitle;

  /// No description provided for @pairRequestsNone.
  ///
  /// In en, this message translates to:
  /// **'No requests'**
  String get pairRequestsNone;

  /// A request made through the rendezvous, away from the home network
  ///
  /// In en, this message translates to:
  /// **'From away'**
  String get pairRequestsAway;

  /// Approve sheet headline
  ///
  /// In en, this message translates to:
  /// **'Let {name} in?'**
  String pairRequestsApproveTitle(String name);

  /// No description provided for @pairRequestsApprove.
  ///
  /// In en, this message translates to:
  /// **'Approve'**
  String get pairRequestsApprove;

  /// No description provided for @pairRequestsDeny.
  ///
  /// In en, this message translates to:
  /// **'Deny'**
  String get pairRequestsDeny;

  /// No description provided for @pairRequestsApproved.
  ///
  /// In en, this message translates to:
  /// **'{name} approved'**
  String pairRequestsApproved(String name);

  /// No description provided for @pairRequestsDenied.
  ///
  /// In en, this message translates to:
  /// **'{name} denied'**
  String pairRequestsDenied(String name);

  /// The request was answered elsewhere, cancelled or expired (409 request_closed)
  ///
  /// In en, this message translates to:
  /// **'Already answered'**
  String get pairRequestsClosed;

  /// No description provided for @pairRequestsFootnote.
  ///
  /// In en, this message translates to:
  /// **'Only approve devices you know'**
  String get pairRequestsFootnote;

  /// Push notice title: a phone asks to join the hub; the body is its name and the hub's
  ///
  /// In en, this message translates to:
  /// **'Wants to join'**
  String get pairRequestsNotice;

  /// The Requests row's value in People
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 waiting} other{{count} waiting}}'**
  String pairRequestsCount(int count);

  /// No description provided for @pairRequestsActivityAsked.
  ///
  /// In en, this message translates to:
  /// **'Asked to join'**
  String get pairRequestsActivityAsked;

  /// No description provided for @pairRequestsActivityApproved.
  ///
  /// In en, this message translates to:
  /// **'Approved {subject}'**
  String pairRequestsActivityApproved(String subject);

  /// No description provided for @pairRequestsActivityDenied.
  ///
  /// In en, this message translates to:
  /// **'Denied {subject}'**
  String pairRequestsActivityDenied(String subject);

  /// No description provided for @pairingWelcomeTitle.
  ///
  /// In en, this message translates to:
  /// **'Your cameras, at home'**
  String get pairingWelcomeTitle;

  /// No description provided for @pairingWelcomeHelper.
  ///
  /// In en, this message translates to:
  /// **'No subscription needed.'**
  String get pairingWelcomeHelper;

  /// No description provided for @pairingFeatureLive.
  ///
  /// In en, this message translates to:
  /// **'Live view in one tap'**
  String get pairingFeatureLive;

  /// No description provided for @pairingFeatureAlerts.
  ///
  /// In en, this message translates to:
  /// **'Alerts from your cameras'**
  String get pairingFeatureAlerts;

  /// No description provided for @pairingFeaturePrivate.
  ///
  /// In en, this message translates to:
  /// **'Private by design'**
  String get pairingFeaturePrivate;

  /// No description provided for @pairingPairHub.
  ///
  /// In en, this message translates to:
  /// **'Pair hub'**
  String get pairingPairHub;

  /// No description provided for @pairingTryDemo.
  ///
  /// In en, this message translates to:
  /// **'Try demo'**
  String get pairingTryDemo;

  /// Button (2 words at most) that opens Set up a hub: on Welcome, and where Phone only says live view away needs a hub (ADR 0103)
  ///
  /// In en, this message translates to:
  /// **'Hub setup'**
  String get pairingSetUpHub;

  /// One line under Get started on Welcome where this device can't be the hub: it opens Set up a hub
  ///
  /// In en, this message translates to:
  /// **'Starts with a hub at home'**
  String get pairingSetUpHubHelper;

  /// Welcome's one main button (2 words at most): this phone or computer as the hub where it can be, else Set up a hub (owner, 2026-12-04)
  ///
  /// In en, this message translates to:
  /// **'Get started'**
  String get pairingGetStarted;

  /// Welcome's small text link that opens Pair (a hub already running at home)
  ///
  /// In en, this message translates to:
  /// **'I have a hub'**
  String get pairingHaveHub;

  /// Pair's small text link, the mirror of pairingHaveHub: opens Set up a hub (ADR 0103), whose It's running comes back to this Pair
  ///
  /// In en, this message translates to:
  /// **'No hub yet?'**
  String get pairingNoHub;

  /// No description provided for @pairingPhoneOnly.
  ///
  /// In en, this message translates to:
  /// **'Phone only'**
  String get pairingPhoneOnly;

  /// No description provided for @pairingPhoneOnlyHelper.
  ///
  /// In en, this message translates to:
  /// **'No hub? This phone runs your cameras.'**
  String get pairingPhoneOnlyHelper;

  /// No description provided for @pairingPhoneFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t start on this phone'**
  String get pairingPhoneFailed;

  /// Settings' row, Switch home's last row and the title of the sheet they open, once a hub is paired: another hub, or Phone only
  ///
  /// In en, this message translates to:
  /// **'Add another home'**
  String get pairingAddHome;

  /// No description provided for @pairingAddHomeHubHelper.
  ///
  /// In en, this message translates to:
  /// **'Scan the code it shows'**
  String get pairingAddHomeHubHelper;

  /// Under Phone only in Add another home: 'their' is the cameras'
  ///
  /// In en, this message translates to:
  /// **'Watch on their Wi-Fi, no hub needed'**
  String get pairingAddHomePhoneHelper;

  /// No description provided for @pairingNameHome.
  ///
  /// In en, this message translates to:
  /// **'Name this home'**
  String get pairingNameHome;

  /// No description provided for @pairingAddHomeAction.
  ///
  /// In en, this message translates to:
  /// **'Add home'**
  String get pairingAddHomeAction;

  /// No description provided for @pairingMoveTitle.
  ///
  /// In en, this message translates to:
  /// **'Move your cameras?'**
  String get pairingMoveTitle;

  /// No description provided for @pairingMoveHelper.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera from this phone goes to {hub}.} other{{count} cameras from this phone go to {hub}.}}'**
  String pairingMoveHelper(int count, String hub);

  /// No description provided for @pairingMove.
  ///
  /// In en, this message translates to:
  /// **'Move'**
  String get pairingMove;

  /// No description provided for @pairingMoveLater.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get pairingMoveLater;

  /// No description provided for @pairingMoved.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera moved} other{{count} cameras moved}}'**
  String pairingMoved(int count);

  /// Headline after a move: these cameras couldn't go to the new hub.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera stayed} other{{count} cameras stayed}}'**
  String pairingMoveStayed(int count);

  /// No description provided for @pairingMoveStayedHelper.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{It still works on this phone.} other{They still work on this phone.}}'**
  String pairingMoveStayedHelper(int count);

  /// No description provided for @pairingMoveRetry.
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get pairingMoveRetry;

  /// No description provided for @pairingTitle.
  ///
  /// In en, this message translates to:
  /// **'Pair your hub'**
  String get pairingTitle;

  /// No description provided for @pairingScanHelper.
  ///
  /// In en, this message translates to:
  /// **'Point at the code your hub shows'**
  String get pairingScanHelper;

  /// No description provided for @pairingPaste.
  ///
  /// In en, this message translates to:
  /// **'Paste link'**
  String get pairingPaste;

  /// No description provided for @pairingPasteTitle.
  ///
  /// In en, this message translates to:
  /// **'Paste the link'**
  String get pairingPasteTitle;

  /// No description provided for @pairingPasteHint.
  ///
  /// In en, this message translates to:
  /// **'camstead://pair?…'**
  String get pairingPasteHint;

  /// No description provided for @pairingPair.
  ///
  /// In en, this message translates to:
  /// **'Pair'**
  String get pairingPair;

  /// No description provided for @pairingConnecting.
  ///
  /// In en, this message translates to:
  /// **'Connecting to {hub}'**
  String pairingConnecting(String hub);

  /// No description provided for @pairingPaired.
  ///
  /// In en, this message translates to:
  /// **'Paired with {hub}'**
  String pairingPaired(String hub);

  /// No description provided for @pairingOpenCameras.
  ///
  /// In en, this message translates to:
  /// **'Open cameras'**
  String get pairingOpenCameras;

  /// No description provided for @pairingTryAgain.
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get pairingTryAgain;

  /// No description provided for @pairingScanAgain.
  ///
  /// In en, this message translates to:
  /// **'Scan again'**
  String get pairingScanAgain;

  /// No description provided for @pairingPinHelper.
  ///
  /// In en, this message translates to:
  /// **'Scan the code on your own hub'**
  String get pairingPinHelper;

  /// No description provided for @pairingCameraUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Camera unavailable'**
  String get pairingCameraUnavailable;

  /// In the viewfinder when the person refused the app the camera, over an Open settings button
  ///
  /// In en, this message translates to:
  /// **'Camera access is off'**
  String get pairingCameraOff;

  /// No description provided for @pairingCameraHelper.
  ///
  /// In en, this message translates to:
  /// **'Paste the link instead'**
  String get pairingCameraHelper;

  /// Pair screen headline (ADR 0107): the hub has an owner, who or an admin must let this phone in
  ///
  /// In en, this message translates to:
  /// **'Waiting for approval'**
  String get pairingWaitingTitle;

  /// One line under Waiting for approval
  ///
  /// In en, this message translates to:
  /// **'Approve it on the hub or an owner\'s phone'**
  String pairingWaitingHelper(String hub);

  /// Pair screen: an owner or admin said no to this phone's request (ADR 0107)
  ///
  /// In en, this message translates to:
  /// **'Request declined'**
  String get pairingDenied;

  /// Pair screen: nobody answered this phone's request within a day (ADR 0107)
  ///
  /// In en, this message translates to:
  /// **'Request expired'**
  String get pairingExpired;

  /// ADR 0109: pair screen headline on a computer with no camera scanner (Windows, Linux)
  ///
  /// In en, this message translates to:
  /// **'Paste your hub\'s link'**
  String get pairingLinkTitle;

  /// One line under pairingLinkTitle: where the camstead://pair link comes from (an invite from the owner, or `camstead-hub pair` on the hub)
  ///
  /// In en, this message translates to:
  /// **'From an invite or your hub\'s pair command'**
  String get pairingLinkHelper;

  /// pairingPinHelper on a computer with no scanner
  ///
  /// In en, this message translates to:
  /// **'Use the link from your own hub'**
  String get pairingPinHelperLink;

  /// pairingScanAgain on a computer with no scanner
  ///
  /// In en, this message translates to:
  /// **'Paste again'**
  String get pairingPasteAgain;

  /// The hub has an owner and this way of pairing can't wait for approval (approval_needed)
  ///
  /// In en, this message translates to:
  /// **'Ask the owner for an invite'**
  String get pairingApprovalNeeded;

  /// Headline of the card a camstead://pair link opened from outside the app shows on a phone before anything is sent (the owner, 2026-12-10)
  ///
  /// In en, this message translates to:
  /// **'Pair with {hub}?'**
  String pairingConfirmTitle(String hub);

  /// One line under pairingConfirmTitle: any web page or app can open a pairing link
  ///
  /// In en, this message translates to:
  /// **'Only pair a hub you trust'**
  String get pairingConfirmHelper;

  /// Pair screen failure: this phone already has a hub with the link's id but another certificate; a link never replaces it
  ///
  /// In en, this message translates to:
  /// **'Hub already paired'**
  String get pairingPinnedElsewhere;

  /// One line under pairingPinnedElsewhere: a hub whose certificate changed (a reinstall) is forgotten in Settings → Hub first
  ///
  /// In en, this message translates to:
  /// **'Forget it in Settings to pair again'**
  String get pairingPinnedElsewhereHelper;

  /// Tablets and desktops, Cameras tab: beside the list while no camera is open (ADR 0108)
  ///
  /// In en, this message translates to:
  /// **'Pick a camera'**
  String get panesCameraTitle;

  /// No description provided for @panesCameraHelper.
  ///
  /// In en, this message translates to:
  /// **'Its live view opens here'**
  String get panesCameraHelper;

  /// Tablets and desktops, History tab: beside the list while no clip is open
  ///
  /// In en, this message translates to:
  /// **'Pick a clip'**
  String get panesClipTitle;

  /// No description provided for @panesClipHelper.
  ///
  /// In en, this message translates to:
  /// **'It plays here'**
  String get panesClipHelper;

  /// Tablets and desktops, Settings tab: beside the list while no page is open
  ///
  /// In en, this message translates to:
  /// **'Pick a setting'**
  String get panesSettingsTitle;

  /// No description provided for @panesSettingsHelper.
  ///
  /// In en, this message translates to:
  /// **'Its page opens here'**
  String get panesSettingsHelper;

  /// Tablets and desktops, Add camera: beside the brand list while no brand is open
  ///
  /// In en, this message translates to:
  /// **'Pick a brand'**
  String get panesBrandTitle;

  /// No description provided for @panesBrandHelper.
  ///
  /// In en, this message translates to:
  /// **'Its setup opens here'**
  String get panesBrandHelper;

  /// No description provided for @perCameraTitle.
  ///
  /// In en, this message translates to:
  /// **'By camera'**
  String get perCameraTitle;

  /// No description provided for @perCameraLive.
  ///
  /// In en, this message translates to:
  /// **'Live'**
  String get perCameraLive;

  /// No description provided for @perCameraHistory.
  ///
  /// In en, this message translates to:
  /// **'History'**
  String get perCameraHistory;

  /// No description provided for @perCameraNewCameras.
  ///
  /// In en, this message translates to:
  /// **'New cameras follow the switches above'**
  String get perCameraNewCameras;

  /// No description provided for @perCameraLabel.
  ///
  /// In en, this message translates to:
  /// **'By camera'**
  String get perCameraLabel;

  /// No description provided for @perCameraNoHistoryHere.
  ///
  /// In en, this message translates to:
  /// **'No history from this camera'**
  String get perCameraNoHistoryHere;

  /// No description provided for @perCameraNoHistoryFrom.
  ///
  /// In en, this message translates to:
  /// **'No history from {camera}'**
  String perCameraNoHistoryFrom(String camera);

  /// No description provided for @perCameraNoHistoryCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{No history from 1 camera} other{No history from {count} cameras}}'**
  String perCameraNoHistoryCount(int count);

  /// No description provided for @plansInfo.
  ///
  /// In en, this message translates to:
  /// **'What\'s this?'**
  String get plansInfo;

  /// No description provided for @plansInfoRelayTitle.
  ///
  /// In en, this message translates to:
  /// **'What\'s away viewing?'**
  String get plansInfoRelayTitle;

  /// No description provided for @plansInfoRelayDirect.
  ///
  /// In en, this message translates to:
  /// **'Direct when it can'**
  String get plansInfoRelayDirect;

  /// No description provided for @plansInfoRelayDirectHelper.
  ///
  /// In en, this message translates to:
  /// **'From most networks. Free.'**
  String get plansInfoRelayDirectHelper;

  /// No description provided for @plansInfoRelayVia.
  ///
  /// In en, this message translates to:
  /// **'Through our server'**
  String get plansInfoRelayVia;

  /// No description provided for @plansInfoRelayViaHelper.
  ///
  /// In en, this message translates to:
  /// **'Only when a direct line is not possible'**
  String get plansInfoRelayViaHelper;

  /// No description provided for @plansInfoRelayFree.
  ///
  /// In en, this message translates to:
  /// **'1 GB free a month'**
  String get plansInfoRelayFree;

  /// No description provided for @plansInfoRelayFreeHelper.
  ///
  /// In en, this message translates to:
  /// **'About 2 hours of video. Plus has 20 GB.'**
  String get plansInfoRelayFreeHelper;

  /// No description provided for @plansInfoRelayHome.
  ///
  /// In en, this message translates to:
  /// **'Never at home'**
  String get plansInfoRelayHome;

  /// No description provided for @plansInfoRelayHomeHelper.
  ///
  /// In en, this message translates to:
  /// **'On your Wi-Fi, it isn\'t used'**
  String get plansInfoRelayHomeHelper;

  /// No description provided for @plansInfoRelayNeedsHub.
  ///
  /// In en, this message translates to:
  /// **'Watching from away runs on a hub'**
  String get plansInfoRelayNeedsHub;

  /// No description provided for @plansInfoBackupWhat.
  ///
  /// In en, this message translates to:
  /// **'Your hub\'s setup, encrypted'**
  String get plansInfoBackupWhat;

  /// No description provided for @plansInfoBackupWhatHelper.
  ///
  /// In en, this message translates to:
  /// **'Cameras, people, settings. Only you have the key'**
  String get plansInfoBackupWhatHelper;

  /// No description provided for @plansInfoBackupRestore.
  ///
  /// In en, this message translates to:
  /// **'Restore it any time'**
  String get plansInfoBackupRestore;

  /// No description provided for @plansInfoBackupRestoreHelper.
  ///
  /// In en, this message translates to:
  /// **'After a reset, or on a new hub'**
  String get plansInfoBackupRestoreHelper;

  /// No description provided for @plansInfoBackupKept.
  ///
  /// In en, this message translates to:
  /// **'Kept 90 days after Plus ends'**
  String get plansInfoBackupKept;

  /// No description provided for @plansInfoBackupKeptHelper.
  ///
  /// In en, this message translates to:
  /// **'Then it\'s deleted'**
  String get plansInfoBackupKeptHelper;

  /// No description provided for @plansInfoBackupNeedsHub.
  ///
  /// In en, this message translates to:
  /// **'It backs up a hub that stays on at home'**
  String get plansInfoBackupNeedsHub;

  /// No description provided for @plansInfoRecordingSelfUpload.
  ///
  /// In en, this message translates to:
  /// **'No hub: the camera uploads'**
  String get plansInfoRecordingSelfUpload;

  /// No description provided for @plansInfoRecordingSelfUploadHelper.
  ///
  /// In en, this message translates to:
  /// **'For cameras that can. Not end-to-end encrypted'**
  String get plansInfoRecordingSelfUploadHelper;

  /// No description provided for @plansInfoSyncWhat.
  ///
  /// In en, this message translates to:
  /// **'Your look on every device'**
  String get plansInfoSyncWhat;

  /// No description provided for @plansInfoSyncWhatHelper.
  ///
  /// In en, this message translates to:
  /// **'Theme and app settings follow your account'**
  String get plansInfoSyncWhatHelper;

  /// No description provided for @plansInfoHistoryTitle.
  ///
  /// In en, this message translates to:
  /// **'Alert history'**
  String get plansInfoHistoryTitle;

  /// No description provided for @plansInfoHistoryWhat.
  ///
  /// In en, this message translates to:
  /// **'30 days of alerts'**
  String get plansInfoHistoryWhat;

  /// No description provided for @plansInfoHistoryWhatHelper.
  ///
  /// In en, this message translates to:
  /// **'Alerts from away stay in your account'**
  String get plansInfoHistoryWhatHelper;

  /// No description provided for @plansInfoHistoryLimits.
  ///
  /// In en, this message translates to:
  /// **'Higher alert limits'**
  String get plansInfoHistoryLimits;

  /// No description provided for @plansInfoHistoryLimitsHelper.
  ///
  /// In en, this message translates to:
  /// **'More alerts an hour from busy cameras'**
  String get plansInfoHistoryLimitsHelper;

  /// No description provided for @plansInfoRecordingTitle.
  ///
  /// In en, this message translates to:
  /// **'Cloud recording'**
  String get plansInfoRecordingTitle;

  /// No description provided for @plansInfoRecordingWhat.
  ///
  /// In en, this message translates to:
  /// **'Per camera, a month'**
  String get plansInfoRecordingWhat;

  /// No description provided for @plansInfoRecordingWhatHelper.
  ///
  /// In en, this message translates to:
  /// **'Priced by what you choose to record'**
  String get plansInfoRecordingWhatHelper;

  /// No description provided for @plansInfoRecordingChoose.
  ///
  /// In en, this message translates to:
  /// **'Events or 24/7'**
  String get plansInfoRecordingChoose;

  /// No description provided for @plansInfoRecordingChooseHelper.
  ///
  /// In en, this message translates to:
  /// **'Standard or HD, kept 1 to 90 days'**
  String get plansInfoRecordingChooseHelper;

  /// No description provided for @plansInfoRecordingSealed.
  ///
  /// In en, this message translates to:
  /// **'Encrypted on your hub'**
  String get plansInfoRecordingSealed;

  /// No description provided for @plansInfoRecordingSealedHelper.
  ///
  /// In en, this message translates to:
  /// **'Only your hub can open the clips'**
  String get plansInfoRecordingSealedHelper;

  /// No description provided for @plansInfoRecordingSeparate.
  ///
  /// In en, this message translates to:
  /// **'Separate from Plus'**
  String get plansInfoRecordingSeparate;

  /// No description provided for @plansInfoRecordingSeparateHelper.
  ///
  /// In en, this message translates to:
  /// **'Change or stop it any time'**
  String get plansInfoRecordingSeparateHelper;

  /// No description provided for @plansRecordingHelper.
  ///
  /// In en, this message translates to:
  /// **'Per camera, priced by what you record'**
  String get plansRecordingHelper;

  /// No description provided for @plansRecordingEvents7.
  ///
  /// In en, this message translates to:
  /// **'Events, kept 7 days'**
  String get plansRecordingEvents7;

  /// No description provided for @plansRecordingContinuous7.
  ///
  /// In en, this message translates to:
  /// **'24/7, kept 7 days'**
  String get plansRecordingContinuous7;

  /// No description provided for @plansRecordingHd30.
  ///
  /// In en, this message translates to:
  /// **'24/7 in HD, kept 30 days'**
  String get plansRecordingHd30;

  /// No description provided for @plansRecordingTypical.
  ///
  /// In en, this message translates to:
  /// **'Typical prices. Yours depends on your setup'**
  String get plansRecordingTypical;

  /// No description provided for @plansRecordingSetUp.
  ///
  /// In en, this message translates to:
  /// **'Set up'**
  String get plansRecordingSetUp;

  /// No description provided for @plansTitle.
  ///
  /// In en, this message translates to:
  /// **'Camstead Plus'**
  String get plansTitle;

  /// No description provided for @plansRowTitle.
  ///
  /// In en, this message translates to:
  /// **'Plan'**
  String get plansRowTitle;

  /// No description provided for @plansFree.
  ///
  /// In en, this message translates to:
  /// **'Free'**
  String get plansFree;

  /// No description provided for @plansPlus.
  ///
  /// In en, this message translates to:
  /// **'Plus'**
  String get plansPlus;

  /// No description provided for @plansLifetime.
  ///
  /// In en, this message translates to:
  /// **'Lifetime Plus'**
  String get plansLifetime;

  /// No description provided for @plansFreePlan.
  ///
  /// In en, this message translates to:
  /// **'Free plan'**
  String get plansFreePlan;

  /// No description provided for @plansStateFree.
  ///
  /// In en, this message translates to:
  /// **'Remote view and alerts, free'**
  String get plansStateFree;

  /// No description provided for @plansStateTrial.
  ///
  /// In en, this message translates to:
  /// **'Free month until {date}'**
  String plansStateTrial(String date);

  /// No description provided for @plansStateRenews.
  ///
  /// In en, this message translates to:
  /// **'Renews {date}'**
  String plansStateRenews(String date);

  /// No description provided for @plansStateEnds.
  ///
  /// In en, this message translates to:
  /// **'Ends {date}, won\'t renew'**
  String plansStateEnds(String date);

  /// No description provided for @plansStateGrace.
  ///
  /// In en, this message translates to:
  /// **'Payment failed. Fix by {date}'**
  String plansStateGrace(String date);

  /// No description provided for @plansStateGraceNoDate.
  ///
  /// In en, this message translates to:
  /// **'Payment failed. Update it in your store'**
  String get plansStateGraceNoDate;

  /// No description provided for @plansStateHold.
  ///
  /// In en, this message translates to:
  /// **'On hold until payment goes through'**
  String get plansStateHold;

  /// No description provided for @plansStateExpired.
  ///
  /// In en, this message translates to:
  /// **'Ended {date}'**
  String plansStateExpired(String date);

  /// No description provided for @plansStateEndedNoDate.
  ///
  /// In en, this message translates to:
  /// **'Ended'**
  String get plansStateEndedNoDate;

  /// No description provided for @plansStateRefunded.
  ///
  /// In en, this message translates to:
  /// **'Refunded, back to free'**
  String get plansStateRefunded;

  /// No description provided for @plansStateLifetime.
  ///
  /// In en, this message translates to:
  /// **'Lifetime'**
  String get plansStateLifetime;

  /// No description provided for @plansRelayMonthly.
  ///
  /// In en, this message translates to:
  /// **'{amount} of away viewing a month'**
  String plansRelayMonthly(String amount);

  /// No description provided for @plansRelayExtra.
  ///
  /// In en, this message translates to:
  /// **'+ {amount} more away viewing'**
  String plansRelayExtra(String amount);

  /// No description provided for @plansRelayTopups.
  ///
  /// In en, this message translates to:
  /// **'{amount} of top-ups left'**
  String plansRelayTopups(String amount);

  /// No description provided for @plansLoadFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t load your plan.'**
  String get plansLoadFailed;

  /// No description provided for @plansSignInTitle.
  ///
  /// In en, this message translates to:
  /// **'Sign in to buy'**
  String get plansSignInTitle;

  /// No description provided for @plansSignInHelper.
  ///
  /// In en, this message translates to:
  /// **'Plans belong to your account.'**
  String get plansSignInHelper;

  /// No description provided for @plansSignIn.
  ///
  /// In en, this message translates to:
  /// **'Sign in'**
  String get plansSignIn;

  /// No description provided for @plansSectionPlus.
  ///
  /// In en, this message translates to:
  /// **'Plus'**
  String get plansSectionPlus;

  /// No description provided for @plansMonthly.
  ///
  /// In en, this message translates to:
  /// **'Monthly'**
  String get plansMonthly;

  /// No description provided for @plansYearly.
  ///
  /// In en, this message translates to:
  /// **'Yearly'**
  String get plansYearly;

  /// No description provided for @plansPerMonth.
  ///
  /// In en, this message translates to:
  /// **'{price} a month'**
  String plansPerMonth(String price);

  /// No description provided for @plansPerYear.
  ///
  /// In en, this message translates to:
  /// **'{price} a year'**
  String plansPerYear(String price);

  /// No description provided for @plansOnce.
  ///
  /// In en, this message translates to:
  /// **'{price} once'**
  String plansOnce(String price);

  /// No description provided for @plansFreeMonth.
  ///
  /// In en, this message translates to:
  /// **'1 month free'**
  String get plansFreeMonth;

  /// No description provided for @plansFounder.
  ///
  /// In en, this message translates to:
  /// **'Founder price'**
  String get plansFounder;

  /// No description provided for @plansFounderLeft.
  ///
  /// In en, this message translates to:
  /// **'{left} left, until {date}'**
  String plansFounderLeft(int left, String date);

  /// No description provided for @plansFounderFirst.
  ///
  /// In en, this message translates to:
  /// **'For the first 1,000 buyers'**
  String get plansFounderFirst;

  /// No description provided for @plansLifetimeHelper.
  ///
  /// In en, this message translates to:
  /// **'Pay once, 5 GB of away viewing a month'**
  String get plansLifetimeHelper;

  /// No description provided for @plansLifetimeTerms.
  ///
  /// In en, this message translates to:
  /// **'Lasts as long as our cloud runs'**
  String get plansLifetimeTerms;

  /// No description provided for @plansCurrent.
  ///
  /// In en, this message translates to:
  /// **'Current'**
  String get plansCurrent;

  /// No description provided for @plansTryFree.
  ///
  /// In en, this message translates to:
  /// **'Try free'**
  String get plansTryFree;

  /// No description provided for @plansSubscribe.
  ///
  /// In en, this message translates to:
  /// **'Subscribe'**
  String get plansSubscribe;

  /// No description provided for @plansBuy.
  ///
  /// In en, this message translates to:
  /// **'Buy'**
  String get plansBuy;

  /// No description provided for @plansSwitch.
  ///
  /// In en, this message translates to:
  /// **'Switch'**
  String get plansSwitch;

  /// No description provided for @plansFeatureRelay.
  ///
  /// In en, this message translates to:
  /// **'20 GB of away viewing a month'**
  String get plansFeatureRelay;

  /// No description provided for @plansFeatureBackup.
  ///
  /// In en, this message translates to:
  /// **'Encrypted hub backup'**
  String get plansFeatureBackup;

  /// No description provided for @plansFeatureSync.
  ///
  /// In en, this message translates to:
  /// **'Settings sync'**
  String get plansFeatureSync;

  /// No description provided for @plansFeatureHistory.
  ///
  /// In en, this message translates to:
  /// **'30 days of alert history'**
  String get plansFeatureHistory;

  /// No description provided for @plansSectionRelay.
  ///
  /// In en, this message translates to:
  /// **'More away viewing'**
  String get plansSectionRelay;

  /// No description provided for @plansExtra.
  ///
  /// In en, this message translates to:
  /// **'Extra {amount}'**
  String plansExtra(String amount);

  /// No description provided for @plansExtraHelper.
  ///
  /// In en, this message translates to:
  /// **'Added every month'**
  String get plansExtraHelper;

  /// No description provided for @plansTopup.
  ///
  /// In en, this message translates to:
  /// **'Top-up {amount}'**
  String plansTopup(String amount);

  /// No description provided for @plansTopupHelper.
  ///
  /// In en, this message translates to:
  /// **'Never expires'**
  String get plansTopupHelper;

  /// No description provided for @plansTopupLeft.
  ///
  /// In en, this message translates to:
  /// **'Never expires, {amount} left'**
  String plansTopupLeft(String amount);

  /// No description provided for @plansUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Not sold here'**
  String get plansUnavailable;

  /// No description provided for @plansRestore.
  ///
  /// In en, this message translates to:
  /// **'Restore purchases'**
  String get plansRestore;

  /// No description provided for @plansManage.
  ///
  /// In en, this message translates to:
  /// **'Change or cancel in your store\'s settings.'**
  String get plansManage;

  /// No description provided for @plansEndsTitle.
  ///
  /// In en, this message translates to:
  /// **'When a plan ends'**
  String get plansEndsTitle;

  /// No description provided for @plansEndsRelay.
  ///
  /// In en, this message translates to:
  /// **'Back to 1 GB a month'**
  String get plansEndsRelay;

  /// No description provided for @plansEndsBackups.
  ///
  /// In en, this message translates to:
  /// **'Hub backups stay for 90 days'**
  String get plansEndsBackups;

  /// No description provided for @plansEndsLocal.
  ///
  /// In en, this message translates to:
  /// **'Your cameras and clips stay'**
  String get plansEndsLocal;

  /// No description provided for @plansPurchased.
  ///
  /// In en, this message translates to:
  /// **'Thanks, you\'re all set'**
  String get plansPurchased;

  /// No description provided for @plansRestored.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 purchase restored} other{{count} purchases restored}}'**
  String plansRestored(int count);

  /// No description provided for @plansNothingToRestore.
  ///
  /// In en, this message translates to:
  /// **'Nothing to restore'**
  String get plansNothingToRestore;

  /// No description provided for @plansPending.
  ///
  /// In en, this message translates to:
  /// **'Waiting for the payment'**
  String get plansPending;

  /// No description provided for @plansMoved.
  ///
  /// In en, this message translates to:
  /// **'Moved to this account'**
  String get plansMoved;

  /// No description provided for @plansFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t finish. Try again.'**
  String get plansFailed;

  /// No description provided for @plansStoreFailed.
  ///
  /// In en, this message translates to:
  /// **'The store didn\'t answer. Try again.'**
  String get plansStoreFailed;

  /// No description provided for @plansRefused.
  ///
  /// In en, this message translates to:
  /// **'The store didn\'t confirm this purchase.'**
  String get plansRefused;

  /// No description provided for @plansOtherAccountTitle.
  ///
  /// In en, this message translates to:
  /// **'Bought on another account'**
  String get plansOtherAccountTitle;

  /// No description provided for @plansOtherAccountHelper.
  ///
  /// In en, this message translates to:
  /// **'Move it here? The other account loses it.'**
  String get plansOtherAccountHelper;

  /// No description provided for @plansMoveHere.
  ///
  /// In en, this message translates to:
  /// **'Move here'**
  String get plansMoveHere;

  /// No description provided for @plansNotNow.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get plansNotNow;

  /// No description provided for @plansGetMore.
  ///
  /// In en, this message translates to:
  /// **'Get more'**
  String get plansGetMore;

  /// No description provided for @plansGetMoreTitle.
  ///
  /// In en, this message translates to:
  /// **'Get more away viewing'**
  String get plansGetMoreTitle;

  /// No description provided for @plansGetMoreUsed.
  ///
  /// In en, this message translates to:
  /// **'{used} of {limit} used'**
  String plansGetMoreUsed(String used, String limit);

  /// No description provided for @plansGetMoreResets.
  ///
  /// In en, this message translates to:
  /// **'Resets {date}'**
  String plansGetMoreResets(String date);

  /// No description provided for @plansGetMorePlus.
  ///
  /// In en, this message translates to:
  /// **'20 GB a month, backups and more'**
  String get plansGetMorePlus;

  /// No description provided for @plansSeeAll.
  ///
  /// In en, this message translates to:
  /// **'All plans'**
  String get plansSeeAll;

  /// No description provided for @plansGetMoreOwner.
  ///
  /// In en, this message translates to:
  /// **'Covers hubs linked to your account.'**
  String get plansGetMoreOwner;

  /// A computer's button in place of Restore purchases: asks Camstead cloud what the account has now (Stripe purchases stay with their account, ADR 0110)
  ///
  /// In en, this message translates to:
  /// **'Refresh'**
  String get plansRefresh;

  /// A computer's button: opens Stripe's billing page (cancel, switch monthly and yearly, the card, invoices)
  ///
  /// In en, this message translates to:
  /// **'Manage'**
  String get plansStripeManage;

  /// Card title while Stripe Checkout is open in the browser
  ///
  /// In en, this message translates to:
  /// **'Finish in your browser'**
  String get plansStripeWaitTitle;

  /// One line under plansStripeWaitTitle: the plan refreshes once paid
  ///
  /// In en, this message translates to:
  /// **'This updates when you\'re done'**
  String get plansStripeWaitHelper;

  /// Toast: Refresh while Checkout is open, and the cloud doesn't show the purchase yet
  ///
  /// In en, this message translates to:
  /// **'Not finished yet'**
  String get plansStripeNotYet;

  /// No description provided for @plansStripeRefreshed.
  ///
  /// In en, this message translates to:
  /// **'Up to date'**
  String get plansStripeRefreshed;

  /// Toast: Manage, but nothing was bought through Stripe yet
  ///
  /// In en, this message translates to:
  /// **'Nothing to manage yet'**
  String get plansStripeNothingToManage;

  /// Toast: it already renews through Stripe (or Lifetime Plus is held); its action opens Manage
  ///
  /// In en, this message translates to:
  /// **'You have this already'**
  String get plansStripeAlreadyYours;

  /// No description provided for @plansElsewhereApple.
  ///
  /// In en, this message translates to:
  /// **'Renews in the App Store'**
  String get plansElsewhereApple;

  /// No description provided for @plansElsewhereGoogle.
  ///
  /// In en, this message translates to:
  /// **'Renews in Google Play'**
  String get plansElsewhereGoogle;

  /// No description provided for @plansElsewhereOther.
  ///
  /// In en, this message translates to:
  /// **'Renews in another store'**
  String get plansElsewhereOther;

  /// One line under plansElsewhere…: Plus renews in another store, so it isn't sold here
  ///
  /// In en, this message translates to:
  /// **'Change or cancel it there'**
  String get plansElsewhereHelper;

  /// No description provided for @plansManageAppStore.
  ///
  /// In en, this message translates to:
  /// **'Change or cancel in the App Store.'**
  String get plansManageAppStore;

  /// No description provided for @plansManageGooglePlay.
  ///
  /// In en, this message translates to:
  /// **'Change or cancel in Google Play.'**
  String get plansManageGooglePlay;

  /// A phone's footnote for a plan bought through Stripe on a computer: no link (store rules, ADR 0110)
  ///
  /// In en, this message translates to:
  /// **'Change or cancel on your computer.'**
  String get plansManageComputer;

  /// A computer's footnote under Refresh and Manage
  ///
  /// In en, this message translates to:
  /// **'Paid through Stripe, in US dollars.'**
  String get plansStripeFootnote;

  /// No description provided for @plansBrowserFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t open your browser.'**
  String get plansBrowserFailed;

  /// Headline over the plan tabs (Free, Unlimited 30, Unlimited 180, Cloud AI; ADR 0118)
  ///
  /// In en, this message translates to:
  /// **'Choose a plan'**
  String get plansChoose;

  /// No description provided for @plansTabFree.
  ///
  /// In en, this message translates to:
  /// **'Free'**
  String get plansTabFree;

  /// No description provided for @plansTabUnlimited30.
  ///
  /// In en, this message translates to:
  /// **'Unlimited 30'**
  String get plansTabUnlimited30;

  /// No description provided for @plansTabUnlimited180.
  ///
  /// In en, this message translates to:
  /// **'Unlimited 180'**
  String get plansTabUnlimited180;

  /// No description provided for @plansTabAi.
  ///
  /// In en, this message translates to:
  /// **'Cloud AI'**
  String get plansTabAi;

  /// No description provided for @plansBundleUnlimited30.
  ///
  /// In en, this message translates to:
  /// **'Cloud Unlimited 30'**
  String get plansBundleUnlimited30;

  /// No description provided for @plansBundleUnlimited180.
  ///
  /// In en, this message translates to:
  /// **'Cloud Unlimited 180'**
  String get plansBundleUnlimited180;

  /// No description provided for @plansBundleAi.
  ///
  /// In en, this message translates to:
  /// **'Cloud AI'**
  String get plansBundleAi;

  /// No description provided for @plansFreeTitle.
  ///
  /// In en, this message translates to:
  /// **'Free, always'**
  String get plansFreeTitle;

  /// No description provided for @plansFreeHelper.
  ///
  /// In en, this message translates to:
  /// **'No account or card needed'**
  String get plansFreeHelper;

  /// No description provided for @plansRecommended.
  ///
  /// In en, this message translates to:
  /// **'Recommended'**
  String get plansRecommended;

  /// Pill on the yearly price card: what a year saves against 12 months
  ///
  /// In en, this message translates to:
  /// **'Save {percent}%'**
  String plansSave(int percent);

  /// No description provided for @plansCheckLive.
  ///
  /// In en, this message translates to:
  /// **'Live view, home and away'**
  String get plansCheckLive;

  /// No description provided for @plansCheckAlerts.
  ///
  /// In en, this message translates to:
  /// **'Alerts with pictures'**
  String get plansCheckAlerts;

  /// No description provided for @plansCheckHub.
  ///
  /// In en, this message translates to:
  /// **'24/7 recording on your hub'**
  String get plansCheckHub;

  /// No description provided for @plansCheckCameras.
  ///
  /// In en, this message translates to:
  /// **'Unlimited cameras'**
  String get plansCheckCameras;

  /// Free: the hub's own AI (person and vehicle detection, search), no cloud
  ///
  /// In en, this message translates to:
  /// **'Local AI: detection, search'**
  String get plansCheckLocalAi;

  /// A bundle's first line: what's free stays, the local AI included; the free lines aren't repeated under a price (ADR 0113)
  ///
  /// In en, this message translates to:
  /// **'Everything in Free'**
  String get plansCheckFree;

  /// No description provided for @plansCheckPlus.
  ///
  /// In en, this message translates to:
  /// **'Everything in Plus'**
  String get plansCheckPlus;

  /// No description provided for @plansCheckCloud.
  ///
  /// In en, this message translates to:
  /// **'Every camera in the cloud'**
  String get plansCheckCloud;

  /// No description provided for @plansCheck30.
  ///
  /// In en, this message translates to:
  /// **'Clips kept 30 days'**
  String get plansCheck30;

  /// No description provided for @plansCheck180.
  ///
  /// In en, this message translates to:
  /// **'Clips kept up to 180 days'**
  String get plansCheck180;

  /// No description provided for @plansCheckCloudAi.
  ///
  /// In en, this message translates to:
  /// **'Cloud AI on your events'**
  String get plansCheckCloudAi;

  /// No description provided for @plansCheckAiEvents.
  ///
  /// In en, this message translates to:
  /// **'{count} descriptions a day'**
  String plansCheckAiEvents(int count);

  /// No description provided for @plansCheckAiQuestions.
  ///
  /// In en, this message translates to:
  /// **'{count} questions a day'**
  String plansCheckAiQuestions(int count);

  /// No description provided for @plansFairUse.
  ///
  /// In en, this message translates to:
  /// **'Fair use: {size} of cloud storage'**
  String plansFairUse(String size);

  /// Under a bundle's Subscribe button (no free trial, ADR 0118)
  ///
  /// In en, this message translates to:
  /// **'{price}/month. Cancel anytime.'**
  String plansBundleTermsMonthly(String price);

  /// No description provided for @plansBundleTermsYearly.
  ///
  /// In en, this message translates to:
  /// **'{price}/year. Cancel anytime.'**
  String plansBundleTermsYearly(String price);

  /// Over Plus, Lifetime Plus, per-camera recording and Extra relay
  ///
  /// In en, this message translates to:
  /// **'More plans'**
  String get plansMorePlans;

  /// Plus screen, with a cloud bundle: what it does now and where to see it
  ///
  /// In en, this message translates to:
  /// **'What your plan does'**
  String get plansNowTitle;

  /// No description provided for @plansNowRecording30.
  ///
  /// In en, this message translates to:
  /// **'Every camera, event clips for 30 days'**
  String get plansNowRecording30;

  /// No description provided for @plansNowRecording180.
  ///
  /// In en, this message translates to:
  /// **'Every camera, event clips up to 180 days'**
  String get plansNowRecording180;

  /// Under Cloud AI on the Plus screen: the Cloud AI page has the switch that turns descriptions on, and Ask
  ///
  /// In en, this message translates to:
  /// **'Turn on descriptions and Ask'**
  String get plansNowAi;

  /// No description provided for @plansStorageTitle.
  ///
  /// In en, this message translates to:
  /// **'Cloud storage'**
  String get plansStorageTitle;

  /// No description provided for @plansStorageUsed.
  ///
  /// In en, this message translates to:
  /// **'{used} of {cap}'**
  String plansStorageUsed(String used, String cap);

  /// No description provided for @plansStorageOk.
  ///
  /// In en, this message translates to:
  /// **'Every camera recording'**
  String get plansStorageOk;

  /// No description provided for @plansStorageWarn.
  ///
  /// In en, this message translates to:
  /// **'Almost full'**
  String get plansStorageWarn;

  /// At the cap: new clips upload on the sub stream only, history kept (ADR 0118)
  ///
  /// In en, this message translates to:
  /// **'Full: main stream paused'**
  String get plansStorageFull;

  /// No description provided for @plansStorageThinned.
  ///
  /// In en, this message translates to:
  /// **'Oldest days removed to fit'**
  String get plansStorageThinned;

  /// No description provided for @ptzTitle.
  ///
  /// In en, this message translates to:
  /// **'Pan and tilt'**
  String get ptzTitle;

  /// No description provided for @ptzHint.
  ///
  /// In en, this message translates to:
  /// **'Presets, guard and tracking'**
  String get ptzHint;

  /// No description provided for @ptzUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This camera can\'t turn'**
  String get ptzUnsupported;

  /// No description provided for @ptzNothing.
  ///
  /// In en, this message translates to:
  /// **'Nothing to set here'**
  String get ptzNothing;

  /// No description provided for @ptzNothingHint.
  ///
  /// In en, this message translates to:
  /// **'Turn it from live view'**
  String get ptzNothingHint;

  /// No description provided for @ptzPresets.
  ///
  /// In en, this message translates to:
  /// **'Presets'**
  String get ptzPresets;

  /// No description provided for @ptzPresetsNone.
  ///
  /// In en, this message translates to:
  /// **'No presets yet'**
  String get ptzPresetsNone;

  /// No description provided for @ptzPresetsFromLive.
  ///
  /// In en, this message translates to:
  /// **'Save new ones from live view'**
  String get ptzPresetsFromLive;

  /// No description provided for @ptzPresetsListOnly.
  ///
  /// In en, this message translates to:
  /// **'This camera can\'t list its presets'**
  String get ptzPresetsListOnly;

  /// No description provided for @ptzPresetName.
  ///
  /// In en, this message translates to:
  /// **'Preset name'**
  String get ptzPresetName;

  /// No description provided for @ptzPresetSave.
  ///
  /// In en, this message translates to:
  /// **'Save here'**
  String get ptzPresetSave;

  /// No description provided for @ptzPresetSaveTitle.
  ///
  /// In en, this message translates to:
  /// **'Save this view'**
  String get ptzPresetSaveTitle;

  /// No description provided for @ptzPresetSaved.
  ///
  /// In en, this message translates to:
  /// **'Preset saved'**
  String get ptzPresetSaved;

  /// No description provided for @ptzPresetRenameTitle.
  ///
  /// In en, this message translates to:
  /// **'Rename preset'**
  String get ptzPresetRenameTitle;

  /// No description provided for @ptzPresetRenameHint.
  ///
  /// In en, this message translates to:
  /// **'The camera turns to it first'**
  String get ptzPresetRenameHint;

  /// No description provided for @ptzPresetRenamed.
  ///
  /// In en, this message translates to:
  /// **'Preset renamed'**
  String get ptzPresetRenamed;

  /// No description provided for @ptzPresetGo.
  ///
  /// In en, this message translates to:
  /// **'Go there'**
  String get ptzPresetGo;

  /// No description provided for @ptzPresetDelete.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get ptzPresetDelete;

  /// No description provided for @ptzPresetDeleteTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete {name}?'**
  String ptzPresetDeleteTitle(String name);

  /// No description provided for @ptzPresetDeleted.
  ///
  /// In en, this message translates to:
  /// **'Preset deleted'**
  String get ptzPresetDeleted;

  /// No description provided for @ptzPresetsFull.
  ///
  /// In en, this message translates to:
  /// **'No room for more presets'**
  String get ptzPresetsFull;

  /// No description provided for @ptzGuard.
  ///
  /// In en, this message translates to:
  /// **'Guard position'**
  String get ptzGuard;

  /// No description provided for @ptzGuardReturn.
  ///
  /// In en, this message translates to:
  /// **'Return to guard'**
  String get ptzGuardReturn;

  /// No description provided for @ptzGuardAfter.
  ///
  /// In en, this message translates to:
  /// **'After'**
  String get ptzGuardAfter;

  /// No description provided for @ptzGuardNotSet.
  ///
  /// In en, this message translates to:
  /// **'Set a guard position first'**
  String get ptzGuardNotSet;

  /// No description provided for @ptzGuardSetHere.
  ///
  /// In en, this message translates to:
  /// **'Set guard here'**
  String get ptzGuardSetHere;

  /// No description provided for @ptzGuardSetHereHint.
  ///
  /// In en, this message translates to:
  /// **'Where the camera points now'**
  String get ptzGuardSetHereHint;

  /// No description provided for @ptzGuardSetTitle.
  ///
  /// In en, this message translates to:
  /// **'Set guard here?'**
  String get ptzGuardSetTitle;

  /// No description provided for @ptzGuardSet.
  ///
  /// In en, this message translates to:
  /// **'Set'**
  String get ptzGuardSet;

  /// No description provided for @ptzGuardGo.
  ///
  /// In en, this message translates to:
  /// **'Go to guard'**
  String get ptzGuardGo;

  /// No description provided for @ptzGuardChip.
  ///
  /// In en, this message translates to:
  /// **'Guard'**
  String get ptzGuardChip;

  /// No description provided for @ptzPatrol.
  ///
  /// In en, this message translates to:
  /// **'Patrol'**
  String get ptzPatrol;

  /// No description provided for @ptzPatrolRunning.
  ///
  /// In en, this message translates to:
  /// **'Patrol now'**
  String get ptzPatrolRunning;

  /// No description provided for @ptzPatrolStops.
  ///
  /// In en, this message translates to:
  /// **'Stops'**
  String get ptzPatrolStops;

  /// No description provided for @ptzPatrolStopCount.
  ///
  /// In en, this message translates to:
  /// **'{n, plural, =0{None} =1{1 preset} other{{n} presets}}'**
  String ptzPatrolStopCount(int n);

  /// No description provided for @ptzPatrolNeedsTwo.
  ///
  /// In en, this message translates to:
  /// **'Pick two presets or more'**
  String get ptzPatrolNeedsTwo;

  /// No description provided for @ptzPatrolDwell.
  ///
  /// In en, this message translates to:
  /// **'Wait at each'**
  String get ptzPatrolDwell;

  /// No description provided for @ptzPatrolSpeed.
  ///
  /// In en, this message translates to:
  /// **'Speed'**
  String get ptzPatrolSpeed;

  /// No description provided for @ptzTracking.
  ///
  /// In en, this message translates to:
  /// **'Auto tracking'**
  String get ptzTracking;

  /// No description provided for @ptzTrackingHint.
  ///
  /// In en, this message translates to:
  /// **'Follows people and pets'**
  String get ptzTrackingHint;

  /// No description provided for @ptzCalibrate.
  ///
  /// In en, this message translates to:
  /// **'Calibrate'**
  String get ptzCalibrate;

  /// No description provided for @ptzCalibrateHint.
  ///
  /// In en, this message translates to:
  /// **'Turns to its limits and back'**
  String get ptzCalibrateHint;

  /// No description provided for @ptzCalibrateTitle.
  ///
  /// In en, this message translates to:
  /// **'Calibrate the motors?'**
  String get ptzCalibrateTitle;

  /// No description provided for @ptzCalibrating.
  ///
  /// In en, this message translates to:
  /// **'Calibrating'**
  String get ptzCalibrating;

  /// No description provided for @ptzSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get ptzSaved;

  /// No description provided for @ptzChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed elsewhere. Showing the latest'**
  String get ptzChanged;

  /// No description provided for @ptzSeconds.
  ///
  /// In en, this message translates to:
  /// **'{n} s'**
  String ptzSeconds(int n);

  /// No description provided for @ptzAdd.
  ///
  /// In en, this message translates to:
  /// **'Add'**
  String get ptzAdd;

  /// No description provided for @ptzAddPreset.
  ///
  /// In en, this message translates to:
  /// **'Save a preset'**
  String get ptzAddPreset;

  /// No description provided for @ptzPresetsEdit.
  ///
  /// In en, this message translates to:
  /// **'Edit'**
  String get ptzPresetsEdit;

  /// No description provided for @recordingsTitle.
  ///
  /// In en, this message translates to:
  /// **'Recordings'**
  String get recordingsTitle;

  /// No description provided for @recordingsSdCard.
  ///
  /// In en, this message translates to:
  /// **'SD card recordings'**
  String get recordingsSdCard;

  /// No description provided for @recordingsSdCardHint.
  ///
  /// In en, this message translates to:
  /// **'What the camera saved itself'**
  String get recordingsSdCardHint;

  /// No description provided for @recordingsNone.
  ///
  /// In en, this message translates to:
  /// **'No recordings on the card'**
  String get recordingsNone;

  /// No description provided for @recordingsEmptyDay.
  ///
  /// In en, this message translates to:
  /// **'Nothing recorded this day'**
  String get recordingsEmptyDay;

  /// No description provided for @recordingsCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 recording} other{{count} recordings}}'**
  String recordingsCount(int count);

  /// Title: when the camera records to its own SD card, hour by hour
  ///
  /// In en, this message translates to:
  /// **'Card schedule'**
  String get sdCardSchedule;

  /// No description provided for @sdCardScheduleHint.
  ///
  /// In en, this message translates to:
  /// **'When the card records, hour by hour'**
  String get sdCardScheduleHint;

  /// No description provided for @sdCardRecordsWhen.
  ///
  /// In en, this message translates to:
  /// **'Records on the card'**
  String get sdCardRecordsWhen;

  /// No description provided for @sdCardScheduleNote.
  ///
  /// In en, this message translates to:
  /// **'Events include the seconds before and after'**
  String get sdCardScheduleNote;

  /// No description provided for @sdCardBothStreams.
  ///
  /// In en, this message translates to:
  /// **'Each recording is kept in Standard and HD'**
  String get sdCardBothStreams;

  /// No description provided for @sdCardUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This card has no schedule'**
  String get sdCardUnsupported;

  /// No description provided for @sdCardSaved.
  ///
  /// In en, this message translates to:
  /// **'Card schedule saved'**
  String get sdCardSaved;

  /// No description provided for @sdCardHdSlower.
  ///
  /// In en, this message translates to:
  /// **'HD files are larger and open slower'**
  String get sdCardHdSlower;

  /// No description provided for @settingsHubSectionPhone.
  ///
  /// In en, this message translates to:
  /// **'Phone only'**
  String get settingsHubSectionPhone;

  /// No description provided for @settingsPhoneOnlyHint.
  ///
  /// In en, this message translates to:
  /// **'Runs your cameras while Camstead is open'**
  String get settingsPhoneOnlyHint;

  /// No description provided for @settingsHubOnlyTitle.
  ///
  /// In en, this message translates to:
  /// **'Needs a hub'**
  String get settingsHubOnlyTitle;

  /// No description provided for @settingsHubOnlyBadge.
  ///
  /// In en, this message translates to:
  /// **'Needs a hub at home'**
  String get settingsHubOnlyBadge;

  /// No description provided for @settingsHubOnlyCloudRecording.
  ///
  /// In en, this message translates to:
  /// **'Cloud recording needs a hub that stays on.'**
  String get settingsHubOnlyCloudRecording;

  /// No description provided for @settingsHubOnlyHomeAway.
  ///
  /// In en, this message translates to:
  /// **'A hub switches it with the app closed.'**
  String get settingsHubOnlyHomeAway;

  /// No description provided for @settingsHubOnlyClipStorage.
  ///
  /// In en, this message translates to:
  /// **'A hub copies clips to your storage.'**
  String get settingsHubOnlyClipStorage;

  /// No description provided for @settingsHubOnlyAutomations.
  ///
  /// In en, this message translates to:
  /// **'A hub runs your rules with the app closed.'**
  String get settingsHubOnlyAutomations;

  /// No description provided for @settingsHubOnlyRecordToPhone.
  ///
  /// In en, this message translates to:
  /// **'A hub records 24/7 with the app closed.'**
  String get settingsHubOnlyRecordToPhone;

  /// No description provided for @settingsHubOnlyTimelapse.
  ///
  /// In en, this message translates to:
  /// **'A hub keeps it going with the app closed.'**
  String get settingsHubOnlyTimelapse;

  /// No description provided for @settingsHubOnlyInfo.
  ///
  /// In en, this message translates to:
  /// **'Run it with the app closed'**
  String get settingsHubOnlyInfo;

  /// No description provided for @settingsHubOnlyCard.
  ///
  /// In en, this message translates to:
  /// **'The camera\'s SD card'**
  String get settingsHubOnlyCard;

  /// No description provided for @settingsHubOnlyCardHelper.
  ///
  /// In en, this message translates to:
  /// **'24/7 or on events, no hub needed'**
  String get settingsHubOnlyCardHelper;

  /// No description provided for @settingsHubOnlyOrHub.
  ///
  /// In en, this message translates to:
  /// **'Or keep a hub at home:'**
  String get settingsHubOnlyOrHub;

  /// No description provided for @settingsHubOnlyComputer.
  ///
  /// In en, this message translates to:
  /// **'A computer at home'**
  String get settingsHubOnlyComputer;

  /// No description provided for @settingsHubOnlyComputerHelper.
  ///
  /// In en, this message translates to:
  /// **'Mac, Windows or Linux, always on'**
  String get settingsHubOnlyComputerHelper;

  /// No description provided for @settingsHubOnlyThisPhoneHelper.
  ///
  /// In en, this message translates to:
  /// **'Kept plugged in at home, as the hub'**
  String get settingsHubOnlyThisPhoneHelper;

  /// No description provided for @settingsHubOnlyOldPhone.
  ///
  /// In en, this message translates to:
  /// **'An old Android phone'**
  String get settingsHubOnlyOldPhone;

  /// No description provided for @settingsHubOnlyOldPhoneHelper.
  ///
  /// In en, this message translates to:
  /// **'Plugged in, set as hub'**
  String get settingsHubOnlyOldPhoneHelper;

  /// No description provided for @settingsHubOnlyCamerasStay.
  ///
  /// In en, this message translates to:
  /// **'Your cameras stay on your Wi-Fi either way.'**
  String get settingsHubOnlyCamerasStay;

  /// No description provided for @settingsHubOnlyPair.
  ///
  /// In en, this message translates to:
  /// **'Pair hub'**
  String get settingsHubOnlyPair;

  /// No description provided for @settingsHubOnlySeeHow.
  ///
  /// In en, this message translates to:
  /// **'See how'**
  String get settingsHubOnlySeeHow;

  /// No description provided for @settingsTitle.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get settingsTitle;

  /// No description provided for @settingsAppearance.
  ///
  /// In en, this message translates to:
  /// **'Appearance'**
  String get settingsAppearance;

  /// No description provided for @settingsHubSection.
  ///
  /// In en, this message translates to:
  /// **'Your hub'**
  String get settingsHubSection;

  /// No description provided for @settingsHub.
  ///
  /// In en, this message translates to:
  /// **'Hub'**
  String get settingsHub;

  /// No description provided for @settingsCameras.
  ///
  /// In en, this message translates to:
  /// **'Cameras'**
  String get settingsCameras;

  /// No description provided for @settingsPairHub.
  ///
  /// In en, this message translates to:
  /// **'Pair a hub'**
  String get settingsPairHub;

  /// No description provided for @settingsLeaveDemo.
  ///
  /// In en, this message translates to:
  /// **'Leave demo'**
  String get settingsLeaveDemo;

  /// No description provided for @settingsAboutSection.
  ///
  /// In en, this message translates to:
  /// **'Camstead'**
  String get settingsAboutSection;

  /// No description provided for @settingsAbout.
  ///
  /// In en, this message translates to:
  /// **'About'**
  String get settingsAbout;

  /// No description provided for @settingsPreview.
  ///
  /// In en, this message translates to:
  /// **'Preview'**
  String get settingsPreview;

  /// No description provided for @settingsSampleCamera.
  ///
  /// In en, this message translates to:
  /// **'Living Room'**
  String get settingsSampleCamera;

  /// No description provided for @settingsTheme.
  ///
  /// In en, this message translates to:
  /// **'Theme'**
  String get settingsTheme;

  /// No description provided for @settingsThemes.
  ///
  /// In en, this message translates to:
  /// **'Themes'**
  String get settingsThemes;

  /// No description provided for @settingsThemeAuto.
  ///
  /// In en, this message translates to:
  /// **'Auto'**
  String get settingsThemeAuto;

  /// No description provided for @settingsSeeAll.
  ///
  /// In en, this message translates to:
  /// **'See all'**
  String get settingsSeeAll;

  /// No description provided for @settingsAccent.
  ///
  /// In en, this message translates to:
  /// **'Accent'**
  String get settingsAccent;

  /// No description provided for @settingsAccentTheme.
  ///
  /// In en, this message translates to:
  /// **'Theme color'**
  String get settingsAccentTheme;

  /// No description provided for @settingsAccentCustom.
  ///
  /// In en, this message translates to:
  /// **'Custom color'**
  String get settingsAccentCustom;

  /// No description provided for @settingsAccentHue.
  ///
  /// In en, this message translates to:
  /// **'Hue {deg}°'**
  String settingsAccentHue(int deg);

  /// No description provided for @settingsFont.
  ///
  /// In en, this message translates to:
  /// **'Font'**
  String get settingsFont;

  /// No description provided for @settingsFontSample.
  ///
  /// In en, this message translates to:
  /// **'Aa'**
  String get settingsFontSample;

  /// No description provided for @settingsFontTheme.
  ///
  /// In en, this message translates to:
  /// **'Theme'**
  String get settingsFontTheme;

  /// No description provided for @settingsFontJakarta.
  ///
  /// In en, this message translates to:
  /// **'Jakarta'**
  String get settingsFontJakarta;

  /// No description provided for @settingsFontInter.
  ///
  /// In en, this message translates to:
  /// **'Inter'**
  String get settingsFontInter;

  /// No description provided for @settingsFontManrope.
  ///
  /// In en, this message translates to:
  /// **'Manrope'**
  String get settingsFontManrope;

  /// No description provided for @settingsFontGrotesk.
  ///
  /// In en, this message translates to:
  /// **'Grotesk'**
  String get settingsFontGrotesk;

  /// No description provided for @settingsTextSize.
  ///
  /// In en, this message translates to:
  /// **'Text size'**
  String get settingsTextSize;

  /// No description provided for @settingsPercent.
  ///
  /// In en, this message translates to:
  /// **'{n}%'**
  String settingsPercent(int n);

  /// No description provided for @settingsCorners.
  ///
  /// In en, this message translates to:
  /// **'Corners'**
  String get settingsCorners;

  /// No description provided for @settingsCornersTheme.
  ///
  /// In en, this message translates to:
  /// **'Theme'**
  String get settingsCornersTheme;

  /// No description provided for @settingsCornersSharp.
  ///
  /// In en, this message translates to:
  /// **'Sharp'**
  String get settingsCornersSharp;

  /// No description provided for @settingsCornersStandard.
  ///
  /// In en, this message translates to:
  /// **'Standard'**
  String get settingsCornersStandard;

  /// No description provided for @settingsCornersRound.
  ///
  /// In en, this message translates to:
  /// **'Round'**
  String get settingsCornersRound;

  /// No description provided for @settingsMotion.
  ///
  /// In en, this message translates to:
  /// **'Motion'**
  String get settingsMotion;

  /// No description provided for @settingsMotionFull.
  ///
  /// In en, this message translates to:
  /// **'Full'**
  String get settingsMotionFull;

  /// No description provided for @settingsMotionReduced.
  ///
  /// In en, this message translates to:
  /// **'Reduced'**
  String get settingsMotionReduced;

  /// No description provided for @settingsHaptics.
  ///
  /// In en, this message translates to:
  /// **'Haptics'**
  String get settingsHaptics;

  /// No description provided for @settingsGrid.
  ///
  /// In en, this message translates to:
  /// **'Camera grid'**
  String get settingsGrid;

  /// No description provided for @settingsGridLarge.
  ///
  /// In en, this message translates to:
  /// **'Large'**
  String get settingsGridLarge;

  /// No description provided for @settingsGridGrid.
  ///
  /// In en, this message translates to:
  /// **'Grid'**
  String get settingsGridGrid;

  /// No description provided for @settingsGridList.
  ///
  /// In en, this message translates to:
  /// **'List'**
  String get settingsGridList;

  /// No description provided for @settingsOverlayName.
  ///
  /// In en, this message translates to:
  /// **'Camera name'**
  String get settingsOverlayName;

  /// No description provided for @settingsOverlayBadges.
  ///
  /// In en, this message translates to:
  /// **'Activity badges'**
  String get settingsOverlayBadges;

  /// No description provided for @settingsOverlayTime.
  ///
  /// In en, this message translates to:
  /// **'Timestamp'**
  String get settingsOverlayTime;

  /// No description provided for @settingsReset.
  ///
  /// In en, this message translates to:
  /// **'Reset all'**
  String get settingsReset;

  /// No description provided for @settingsRenameHub.
  ///
  /// In en, this message translates to:
  /// **'Rename hub'**
  String get settingsRenameHub;

  /// No description provided for @settingsRenamed.
  ///
  /// In en, this message translates to:
  /// **'Renamed'**
  String get settingsRenamed;

  /// No description provided for @settingsRole.
  ///
  /// In en, this message translates to:
  /// **'You are'**
  String get settingsRole;

  /// No description provided for @settingsVersion.
  ///
  /// In en, this message translates to:
  /// **'Version'**
  String get settingsVersion;

  /// No description provided for @settingsAddress.
  ///
  /// In en, this message translates to:
  /// **'Address'**
  String get settingsAddress;

  /// No description provided for @settingsConnection.
  ///
  /// In en, this message translates to:
  /// **'Connected via'**
  String get settingsConnection;

  /// No description provided for @settingsRouteLan.
  ///
  /// In en, this message translates to:
  /// **'Home network'**
  String get settingsRouteLan;

  /// No description provided for @settingsRouteVpn.
  ///
  /// In en, this message translates to:
  /// **'Private network'**
  String get settingsRouteVpn;

  /// No description provided for @settingsRouteRelay.
  ///
  /// In en, this message translates to:
  /// **'Away link'**
  String get settingsRouteRelay;

  /// No description provided for @settingsAway.
  ///
  /// In en, this message translates to:
  /// **'Away from home'**
  String get settingsAway;

  /// No description provided for @settingsAwayVpn.
  ///
  /// In en, this message translates to:
  /// **'Your VPN'**
  String get settingsAwayVpn;

  /// No description provided for @settingsAwayHelper.
  ///
  /// In en, this message translates to:
  /// **'Helper'**
  String get settingsAwayHelper;

  /// No description provided for @settingsAwayBoth.
  ///
  /// In en, this message translates to:
  /// **'VPN + helper'**
  String get settingsAwayBoth;

  /// No description provided for @settingsAwayWorks.
  ///
  /// In en, this message translates to:
  /// **'Works'**
  String get settingsAwayWorks;

  /// No description provided for @settingsAwayOff.
  ///
  /// In en, this message translates to:
  /// **'Home only'**
  String get settingsAwayOff;

  /// No description provided for @settingsAwayCamstead.
  ///
  /// In en, this message translates to:
  /// **'Camstead cloud'**
  String get settingsAwayCamstead;

  /// No description provided for @settingsAwayCustom.
  ///
  /// In en, this message translates to:
  /// **'Your own helper'**
  String get settingsAwayCustom;

  /// No description provided for @settingsAwayIntro.
  ///
  /// In en, this message translates to:
  /// **'How you reach cameras when out.'**
  String get settingsAwayIntro;

  /// No description provided for @settingsAwayCamsteadHelper.
  ///
  /// In en, this message translates to:
  /// **'Watch and get alerts anywhere'**
  String get settingsAwayCamsteadHelper;

  /// No description provided for @settingsAwayOffHelper.
  ///
  /// In en, this message translates to:
  /// **'No watching or alerts when out'**
  String get settingsAwayOffHelper;

  /// Away from home: the confirm sheet's headline when Home only is chosen on a hub that reaches outside now. Its button is settingsAwayOff (Home only).
  ///
  /// In en, this message translates to:
  /// **'Turn off away access?'**
  String get settingsAwayOffConfirm;

  /// No description provided for @settingsAwayOffConfirmHelper.
  ///
  /// In en, this message translates to:
  /// **'Watching and alerts stop when you\'re out'**
  String get settingsAwayOffConfirmHelper;

  /// No description provided for @settingsAwayCustomHelper.
  ///
  /// In en, this message translates to:
  /// **'For self-hosters.'**
  String get settingsAwayCustomHelper;

  /// No description provided for @settingsAwayCustomField.
  ///
  /// In en, this message translates to:
  /// **'Helper address'**
  String get settingsAwayCustomField;

  /// No description provided for @settingsAwayLocked.
  ///
  /// In en, this message translates to:
  /// **'Set on the hub.'**
  String get settingsAwayLocked;

  /// No description provided for @settingsAwayOnline.
  ///
  /// In en, this message translates to:
  /// **'Connected'**
  String get settingsAwayOnline;

  /// No description provided for @settingsAwayConnecting.
  ///
  /// In en, this message translates to:
  /// **'Connecting…'**
  String get settingsAwayConnecting;

  /// No description provided for @settingsAwaySaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get settingsAwaySaved;

  /// No description provided for @settingsDevices.
  ///
  /// In en, this message translates to:
  /// **'Paired devices'**
  String get settingsDevices;

  /// No description provided for @settingsActivity.
  ///
  /// In en, this message translates to:
  /// **'Activity'**
  String get settingsActivity;

  /// No description provided for @settingsActivityEmpty.
  ///
  /// In en, this message translates to:
  /// **'Nothing yet'**
  String get settingsActivityEmpty;

  /// No description provided for @settingsActivityMore.
  ///
  /// In en, this message translates to:
  /// **'Show more'**
  String get settingsActivityMore;

  /// No description provided for @settingsActivityPaired.
  ///
  /// In en, this message translates to:
  /// **'Joined'**
  String get settingsActivityPaired;

  /// No description provided for @settingsActivityDeviceRemoved.
  ///
  /// In en, this message translates to:
  /// **'Removed {subject}'**
  String settingsActivityDeviceRemoved(String subject);

  /// No description provided for @settingsActivityInvite.
  ///
  /// In en, this message translates to:
  /// **'Made an invite'**
  String get settingsActivityInvite;

  /// No description provided for @settingsActivityHubRenamed.
  ///
  /// In en, this message translates to:
  /// **'Renamed the hub'**
  String get settingsActivityHubRenamed;

  /// Activity, Phone only: the name on top of Cameras changed
  ///
  /// In en, this message translates to:
  /// **'Changed the name'**
  String get settingsActivityHubRenamedPhone;

  /// No description provided for @settingsActivityHome.
  ///
  /// In en, this message translates to:
  /// **'Set to Home'**
  String get settingsActivityHome;

  /// No description provided for @settingsActivityAway.
  ///
  /// In en, this message translates to:
  /// **'Set to Away'**
  String get settingsActivityAway;

  /// No description provided for @settingsActivityAutomation.
  ///
  /// In en, this message translates to:
  /// **'Changed Home & Away'**
  String get settingsActivityAutomation;

  /// No description provided for @settingsActivityCameraAdded.
  ///
  /// In en, this message translates to:
  /// **'Added {subject}'**
  String settingsActivityCameraAdded(String subject);

  /// No description provided for @settingsActivityCameraRenamed.
  ///
  /// In en, this message translates to:
  /// **'Renamed {subject}'**
  String settingsActivityCameraRenamed(String subject);

  /// No description provided for @settingsActivityCameraRemoved.
  ///
  /// In en, this message translates to:
  /// **'Removed {subject}'**
  String settingsActivityCameraRemoved(String subject);

  /// No description provided for @settingsActivityCameraSettings.
  ///
  /// In en, this message translates to:
  /// **'Changed {subject} settings'**
  String settingsActivityCameraSettings(String subject);

  /// No description provided for @settingsActivityPrivacyOn.
  ///
  /// In en, this message translates to:
  /// **'Privacy on: {subject}'**
  String settingsActivityPrivacyOn(String subject);

  /// No description provided for @settingsActivityPrivacyOff.
  ///
  /// In en, this message translates to:
  /// **'Privacy off: {subject}'**
  String settingsActivityPrivacyOff(String subject);

  /// No description provided for @settingsActivityLightOn.
  ///
  /// In en, this message translates to:
  /// **'Light on: {subject}'**
  String settingsActivityLightOn(String subject);

  /// No description provided for @settingsActivityLightOff.
  ///
  /// In en, this message translates to:
  /// **'Light off: {subject}'**
  String settingsActivityLightOff(String subject);

  /// No description provided for @settingsActivitySirenOn.
  ///
  /// In en, this message translates to:
  /// **'Siren on: {subject}'**
  String settingsActivitySirenOn(String subject);

  /// No description provided for @settingsActivitySirenOff.
  ///
  /// In en, this message translates to:
  /// **'Siren off: {subject}'**
  String settingsActivitySirenOff(String subject);

  /// No description provided for @settingsActivityWatched.
  ///
  /// In en, this message translates to:
  /// **'Watched {subject}'**
  String settingsActivityWatched(String subject);

  /// No description provided for @settingsActivityTalked.
  ///
  /// In en, this message translates to:
  /// **'Talked through {subject}'**
  String settingsActivityTalked(String subject);

  /// No description provided for @settingsActivityRecorded.
  ///
  /// In en, this message translates to:
  /// **'Recorded {subject}'**
  String settingsActivityRecorded(String subject);

  /// No description provided for @settingsActivityStoppedRecording.
  ///
  /// In en, this message translates to:
  /// **'Stopped recording {subject}'**
  String settingsActivityStoppedRecording(String subject);

  /// No description provided for @settingsActivityEventDeleted.
  ///
  /// In en, this message translates to:
  /// **'Deleted an event'**
  String get settingsActivityEventDeleted;

  /// No description provided for @settingsActivityClipDeleted.
  ///
  /// In en, this message translates to:
  /// **'Deleted a clip'**
  String get settingsActivityClipDeleted;

  /// No description provided for @settingsActivityStorage.
  ///
  /// In en, this message translates to:
  /// **'Changed clip storage'**
  String get settingsActivityStorage;

  /// No description provided for @settingsActivityCloud.
  ///
  /// In en, this message translates to:
  /// **'Changed away access'**
  String get settingsActivityCloud;

  /// No description provided for @settingsActivityAccountLinked.
  ///
  /// In en, this message translates to:
  /// **'Linked the hub to an account'**
  String get settingsActivityAccountLinked;

  /// No description provided for @settingsActivityAccountUnlinked.
  ///
  /// In en, this message translates to:
  /// **'Unlinked the hub'**
  String get settingsActivityAccountUnlinked;

  /// No description provided for @settingsActivityRejoined.
  ///
  /// In en, this message translates to:
  /// **'Rejoined as owner'**
  String get settingsActivityRejoined;

  /// No description provided for @settingsActivityRejoinedMember.
  ///
  /// In en, this message translates to:
  /// **'Rejoined by signing in'**
  String get settingsActivityRejoinedMember;

  /// No description provided for @settingsActivityRestored.
  ///
  /// In en, this message translates to:
  /// **'Restored from a backup'**
  String get settingsActivityRestored;

  /// No description provided for @settingsActivityJoinApproved.
  ///
  /// In en, this message translates to:
  /// **'Let someone see {subject}'**
  String settingsActivityJoinApproved(String subject);

  /// No description provided for @settingsRelay.
  ///
  /// In en, this message translates to:
  /// **'Away viewing this month'**
  String get settingsRelay;

  /// No description provided for @settingsRelayUsage.
  ///
  /// In en, this message translates to:
  /// **'{used} of {limit}'**
  String settingsRelayUsage(String used, String limit);

  /// No description provided for @settingsRelayResets.
  ///
  /// In en, this message translates to:
  /// **'Resets {date}'**
  String settingsRelayResets(String date);

  /// No description provided for @settingsRelayLimited.
  ///
  /// In en, this message translates to:
  /// **'Limit reached'**
  String get settingsRelayLimited;

  /// No description provided for @settingsRelayPaused.
  ///
  /// In en, this message translates to:
  /// **'Paused'**
  String get settingsRelayPaused;

  /// No description provided for @settingsActivityRoleChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed {subject}\'s role'**
  String settingsActivityRoleChanged(String subject);

  /// No description provided for @settingsActivityAccessChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed {subject}\'s cameras'**
  String settingsActivityAccessChanged(String subject);

  /// No description provided for @settingsActivityGroupCreated.
  ///
  /// In en, this message translates to:
  /// **'Created {subject}'**
  String settingsActivityGroupCreated(String subject);

  /// No description provided for @settingsActivityGroupChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed {subject}'**
  String settingsActivityGroupChanged(String subject);

  /// No description provided for @settingsActivityGroupDeleted.
  ///
  /// In en, this message translates to:
  /// **'Deleted {subject}'**
  String settingsActivityGroupDeleted(String subject);

  /// No description provided for @settingsActivityOther.
  ///
  /// In en, this message translates to:
  /// **'Changed something'**
  String get settingsActivityOther;

  /// No description provided for @settingsDeviceCurrent.
  ///
  /// In en, this message translates to:
  /// **'{name} · This device'**
  String settingsDeviceCurrent(String name);

  /// No description provided for @settingsDeviceRemoved.
  ///
  /// In en, this message translates to:
  /// **'Device removed'**
  String get settingsDeviceRemoved;

  /// No description provided for @settingsInvite.
  ///
  /// In en, this message translates to:
  /// **'Invite family'**
  String get settingsInvite;

  /// No description provided for @settingsInviteTitle.
  ///
  /// In en, this message translates to:
  /// **'Invite family'**
  String get settingsInviteTitle;

  /// No description provided for @settingsInviteHelper.
  ///
  /// In en, this message translates to:
  /// **'Scan it, or send the link'**
  String get settingsInviteHelper;

  /// No description provided for @settingsInviteExpires.
  ///
  /// In en, this message translates to:
  /// **'Works until {time}'**
  String settingsInviteExpires(String time);

  /// No description provided for @settingsForget.
  ///
  /// In en, this message translates to:
  /// **'Forget hub'**
  String get settingsForget;

  /// No description provided for @settingsForgetTitle.
  ///
  /// In en, this message translates to:
  /// **'Forget this hub?'**
  String get settingsForgetTitle;

  /// No description provided for @settingsForgetHelper.
  ///
  /// In en, this message translates to:
  /// **'You can pair again any time'**
  String get settingsForgetHelper;

  /// No description provided for @settingsRemoveCamera.
  ///
  /// In en, this message translates to:
  /// **'Remove {name}?'**
  String settingsRemoveCamera(String name);

  /// No description provided for @settingsCameraRemoved.
  ///
  /// In en, this message translates to:
  /// **'Camera removed'**
  String get settingsCameraRemoved;

  /// No description provided for @settingsVersionValue.
  ///
  /// In en, this message translates to:
  /// **'Version {version} ({build})'**
  String settingsVersionValue(String version, String build);

  /// No description provided for @settingsOpenSource.
  ///
  /// In en, this message translates to:
  /// **'Open source · MPL-2.0'**
  String get settingsOpenSource;

  /// No description provided for @settingsLicenses.
  ///
  /// In en, this message translates to:
  /// **'Licenses'**
  String get settingsLicenses;

  /// No description provided for @settingsSourceCode.
  ///
  /// In en, this message translates to:
  /// **'Source code'**
  String get settingsSourceCode;

  /// No description provided for @settingsControlSounds.
  ///
  /// In en, this message translates to:
  /// **'Sounds'**
  String get settingsControlSounds;

  /// No description provided for @settingsControlDisplay.
  ///
  /// In en, this message translates to:
  /// **'Display'**
  String get settingsControlDisplay;

  /// No description provided for @settingsControlLights.
  ///
  /// In en, this message translates to:
  /// **'Lights'**
  String get settingsControlLights;

  /// No description provided for @settingsControlRecording.
  ///
  /// In en, this message translates to:
  /// **'Camera recording'**
  String get settingsControlRecording;

  /// No description provided for @settingsControlTracking.
  ///
  /// In en, this message translates to:
  /// **'Auto tracking'**
  String get settingsControlTracking;

  /// No description provided for @settingsControlMaintenance.
  ///
  /// In en, this message translates to:
  /// **'Maintenance'**
  String get settingsControlMaintenance;

  /// No description provided for @settingsControlTime.
  ///
  /// In en, this message translates to:
  /// **'Time sync'**
  String get settingsControlTime;

  /// No description provided for @settingsControlDevice.
  ///
  /// In en, this message translates to:
  /// **'Device info'**
  String get settingsControlDevice;

  /// No description provided for @settingsControlNetwork.
  ///
  /// In en, this message translates to:
  /// **'Network information'**
  String get settingsControlNetwork;

  /// No description provided for @settingsControlStorage.
  ///
  /// In en, this message translates to:
  /// **'Camera storage'**
  String get settingsControlStorage;

  /// No description provided for @settingsControlSpeakerVolume.
  ///
  /// In en, this message translates to:
  /// **'Speaker volume'**
  String get settingsControlSpeakerVolume;

  /// No description provided for @settingsControlRecordAudio.
  ///
  /// In en, this message translates to:
  /// **'Record audio'**
  String get settingsControlRecordAudio;

  /// No description provided for @settingsControlDayNight.
  ///
  /// In en, this message translates to:
  /// **'Day and night'**
  String get settingsControlDayNight;

  /// No description provided for @settingsControlDayNightThreshold.
  ///
  /// In en, this message translates to:
  /// **'Night threshold'**
  String get settingsControlDayNightThreshold;

  /// No description provided for @settingsControlMirror.
  ///
  /// In en, this message translates to:
  /// **'Mirror image'**
  String get settingsControlMirror;

  /// No description provided for @settingsControlFlip.
  ///
  /// In en, this message translates to:
  /// **'Flip image'**
  String get settingsControlFlip;

  /// No description provided for @settingsControlAntiFlicker.
  ///
  /// In en, this message translates to:
  /// **'Flicker control'**
  String get settingsControlAntiFlicker;

  /// No description provided for @settingsControlBacklight.
  ///
  /// In en, this message translates to:
  /// **'Backlight'**
  String get settingsControlBacklight;

  /// No description provided for @settingsControlExposure.
  ///
  /// In en, this message translates to:
  /// **'Exposure'**
  String get settingsControlExposure;

  /// No description provided for @settingsControlWhiteBalance.
  ///
  /// In en, this message translates to:
  /// **'White balance'**
  String get settingsControlWhiteBalance;

  /// No description provided for @settingsControlRedGain.
  ///
  /// In en, this message translates to:
  /// **'Red level'**
  String get settingsControlRedGain;

  /// No description provided for @settingsControlBlueGain.
  ///
  /// In en, this message translates to:
  /// **'Blue level'**
  String get settingsControlBlueGain;

  /// No description provided for @settingsControlNoiseReduction.
  ///
  /// In en, this message translates to:
  /// **'Noise reduction'**
  String get settingsControlNoiseReduction;

  /// No description provided for @settingsControlHdr.
  ///
  /// In en, this message translates to:
  /// **'HDR'**
  String get settingsControlHdr;

  /// No description provided for @settingsControlShowName.
  ///
  /// In en, this message translates to:
  /// **'Show camera name'**
  String get settingsControlShowName;

  /// No description provided for @settingsControlOverlayName.
  ///
  /// In en, this message translates to:
  /// **'Camera name'**
  String get settingsControlOverlayName;

  /// No description provided for @settingsControlNamePosition.
  ///
  /// In en, this message translates to:
  /// **'Name position'**
  String get settingsControlNamePosition;

  /// No description provided for @settingsControlShowTime.
  ///
  /// In en, this message translates to:
  /// **'Show time'**
  String get settingsControlShowTime;

  /// No description provided for @settingsControlTimePosition.
  ///
  /// In en, this message translates to:
  /// **'Time position'**
  String get settingsControlTimePosition;

  /// No description provided for @settingsControlWatermark.
  ///
  /// In en, this message translates to:
  /// **'Watermark'**
  String get settingsControlWatermark;

  /// No description provided for @settingsControlHdBitrate.
  ///
  /// In en, this message translates to:
  /// **'HD bitrate'**
  String get settingsControlHdBitrate;

  /// No description provided for @settingsControlHdFps.
  ///
  /// In en, this message translates to:
  /// **'HD frame rate'**
  String get settingsControlHdFps;

  /// No description provided for @settingsControlSdBitrate.
  ///
  /// In en, this message translates to:
  /// **'Standard bitrate'**
  String get settingsControlSdBitrate;

  /// No description provided for @settingsControlSdFps.
  ///
  /// In en, this message translates to:
  /// **'Standard frame rate'**
  String get settingsControlSdFps;

  /// No description provided for @settingsControlInfrared.
  ///
  /// In en, this message translates to:
  /// **'Infrared lights'**
  String get settingsControlInfrared;

  /// No description provided for @settingsControlStatusLight.
  ///
  /// In en, this message translates to:
  /// **'Status light'**
  String get settingsControlStatusLight;

  /// No description provided for @settingsControlRecordingEnabled.
  ///
  /// In en, this message translates to:
  /// **'Record to card'**
  String get settingsControlRecordingEnabled;

  /// No description provided for @settingsControlOverwrite.
  ///
  /// In en, this message translates to:
  /// **'Overwrite old recordings'**
  String get settingsControlOverwrite;

  /// No description provided for @settingsControlPreRecording.
  ///
  /// In en, this message translates to:
  /// **'Record before events'**
  String get settingsControlPreRecording;

  /// No description provided for @settingsControlPostRecording.
  ///
  /// In en, this message translates to:
  /// **'Record after events'**
  String get settingsControlPostRecording;

  /// No description provided for @settingsControlRecordAlways.
  ///
  /// In en, this message translates to:
  /// **'Record around the clock'**
  String get settingsControlRecordAlways;

  /// No description provided for @settingsControlAutoTracking.
  ///
  /// In en, this message translates to:
  /// **'Follow movement'**
  String get settingsControlAutoTracking;

  /// No description provided for @settingsControlTrackingStop.
  ///
  /// In en, this message translates to:
  /// **'Return after stopping'**
  String get settingsControlTrackingStop;

  /// No description provided for @settingsControlTrackingLost.
  ///
  /// In en, this message translates to:
  /// **'Return after losing subject'**
  String get settingsControlTrackingLost;

  /// No description provided for @settingsControlAutoReboot.
  ///
  /// In en, this message translates to:
  /// **'Scheduled restart'**
  String get settingsControlAutoReboot;

  /// No description provided for @settingsControlRebootDay.
  ///
  /// In en, this message translates to:
  /// **'Restart day'**
  String get settingsControlRebootDay;

  /// No description provided for @settingsControlRebootHour.
  ///
  /// In en, this message translates to:
  /// **'Restart hour'**
  String get settingsControlRebootHour;

  /// No description provided for @settingsControlRebootMinute.
  ///
  /// In en, this message translates to:
  /// **'Restart minute'**
  String get settingsControlRebootMinute;

  /// No description provided for @settingsControlNtpEnabled.
  ///
  /// In en, this message translates to:
  /// **'Automatic time'**
  String get settingsControlNtpEnabled;

  /// No description provided for @settingsControlNtpServer.
  ///
  /// In en, this message translates to:
  /// **'Time server'**
  String get settingsControlNtpServer;

  /// No description provided for @settingsControlNtpPort.
  ///
  /// In en, this message translates to:
  /// **'Time server port'**
  String get settingsControlNtpPort;

  /// No description provided for @settingsControlNtpInterval.
  ///
  /// In en, this message translates to:
  /// **'Sync interval'**
  String get settingsControlNtpInterval;

  /// No description provided for @settingsControlDeviceName.
  ///
  /// In en, this message translates to:
  /// **'Device name'**
  String get settingsControlDeviceName;

  /// No description provided for @settingsControlModel.
  ///
  /// In en, this message translates to:
  /// **'Model'**
  String get settingsControlModel;

  /// No description provided for @settingsControlHardware.
  ///
  /// In en, this message translates to:
  /// **'Hardware'**
  String get settingsControlHardware;

  /// No description provided for @settingsControlFirmware.
  ///
  /// In en, this message translates to:
  /// **'Firmware'**
  String get settingsControlFirmware;

  /// No description provided for @settingsControlBuildDate.
  ///
  /// In en, this message translates to:
  /// **'Build date'**
  String get settingsControlBuildDate;

  /// No description provided for @settingsControlSerial.
  ///
  /// In en, this message translates to:
  /// **'Serial number'**
  String get settingsControlSerial;

  /// No description provided for @settingsControlActiveLink.
  ///
  /// In en, this message translates to:
  /// **'Connection'**
  String get settingsControlActiveLink;

  /// No description provided for @settingsControlAddressMode.
  ///
  /// In en, this message translates to:
  /// **'Address mode'**
  String get settingsControlAddressMode;

  /// No description provided for @settingsControlIpAddress.
  ///
  /// In en, this message translates to:
  /// **'IP address'**
  String get settingsControlIpAddress;

  /// No description provided for @settingsControlSubnetMask.
  ///
  /// In en, this message translates to:
  /// **'Subnet mask'**
  String get settingsControlSubnetMask;

  /// No description provided for @settingsControlGateway.
  ///
  /// In en, this message translates to:
  /// **'Gateway'**
  String get settingsControlGateway;

  /// No description provided for @settingsControlDnsPrimary.
  ///
  /// In en, this message translates to:
  /// **'Primary DNS'**
  String get settingsControlDnsPrimary;

  /// No description provided for @settingsControlDnsSecondary.
  ///
  /// In en, this message translates to:
  /// **'Secondary DNS'**
  String get settingsControlDnsSecondary;

  /// No description provided for @settingsControlMacAddress.
  ///
  /// In en, this message translates to:
  /// **'MAC address'**
  String get settingsControlMacAddress;

  /// No description provided for @settingsControlWifiSignal.
  ///
  /// In en, this message translates to:
  /// **'Wi-Fi signal'**
  String get settingsControlWifiSignal;

  /// No description provided for @settingsControlCardCapacity.
  ///
  /// In en, this message translates to:
  /// **'Card capacity'**
  String get settingsControlCardCapacity;

  /// No description provided for @settingsControlCardFree.
  ///
  /// In en, this message translates to:
  /// **'Free space'**
  String get settingsControlCardFree;

  /// No description provided for @settingsControlCardMounted.
  ///
  /// In en, this message translates to:
  /// **'Card connected'**
  String get settingsControlCardMounted;

  /// No description provided for @settingsControlCardFormatted.
  ///
  /// In en, this message translates to:
  /// **'Card formatted'**
  String get settingsControlCardFormatted;

  /// No description provided for @settingsChoice0.
  ///
  /// In en, this message translates to:
  /// **'Auto'**
  String get settingsChoice0;

  /// No description provided for @settingsChoice1.
  ///
  /// In en, this message translates to:
  /// **'Color'**
  String get settingsChoice1;

  /// No description provided for @settingsChoice2.
  ///
  /// In en, this message translates to:
  /// **'Black and white'**
  String get settingsChoice2;

  /// No description provided for @settingsChoice3.
  ///
  /// In en, this message translates to:
  /// **'On'**
  String get settingsChoice3;

  /// No description provided for @settingsChoice4.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get settingsChoice4;

  /// No description provided for @settingsChoice5.
  ///
  /// In en, this message translates to:
  /// **'Other'**
  String get settingsChoice5;

  /// No description provided for @settingsChoice6.
  ///
  /// In en, this message translates to:
  /// **'50 Hz'**
  String get settingsChoice6;

  /// No description provided for @settingsChoice7.
  ///
  /// In en, this message translates to:
  /// **'60 Hz'**
  String get settingsChoice7;

  /// No description provided for @settingsChoice8.
  ///
  /// In en, this message translates to:
  /// **'Backlight correction'**
  String get settingsChoice8;

  /// No description provided for @settingsChoice9.
  ///
  /// In en, this message translates to:
  /// **'Dynamic range'**
  String get settingsChoice9;

  /// No description provided for @settingsChoice10.
  ///
  /// In en, this message translates to:
  /// **'Low noise'**
  String get settingsChoice10;

  /// No description provided for @settingsChoice11.
  ///
  /// In en, this message translates to:
  /// **'Less motion blur'**
  String get settingsChoice11;

  /// No description provided for @settingsChoice12.
  ///
  /// In en, this message translates to:
  /// **'Manual'**
  String get settingsChoice12;

  /// No description provided for @settingsChoice13.
  ///
  /// In en, this message translates to:
  /// **'Upper left'**
  String get settingsChoice13;

  /// No description provided for @settingsChoice14.
  ///
  /// In en, this message translates to:
  /// **'Top center'**
  String get settingsChoice14;

  /// No description provided for @settingsChoice15.
  ///
  /// In en, this message translates to:
  /// **'Upper right'**
  String get settingsChoice15;

  /// No description provided for @settingsChoice16.
  ///
  /// In en, this message translates to:
  /// **'Lower left'**
  String get settingsChoice16;

  /// No description provided for @settingsChoice17.
  ///
  /// In en, this message translates to:
  /// **'Bottom center'**
  String get settingsChoice17;

  /// No description provided for @settingsChoice18.
  ///
  /// In en, this message translates to:
  /// **'Lower right'**
  String get settingsChoice18;

  /// No description provided for @settingsChoice19.
  ///
  /// In en, this message translates to:
  /// **'15 seconds'**
  String get settingsChoice19;

  /// No description provided for @settingsChoice20.
  ///
  /// In en, this message translates to:
  /// **'30 seconds'**
  String get settingsChoice20;

  /// No description provided for @settingsChoice21.
  ///
  /// In en, this message translates to:
  /// **'1 minute'**
  String get settingsChoice21;

  /// No description provided for @settingsChoice22.
  ///
  /// In en, this message translates to:
  /// **'Every day'**
  String get settingsChoice22;

  /// No description provided for @settingsChoice23.
  ///
  /// In en, this message translates to:
  /// **'Sunday'**
  String get settingsChoice23;

  /// No description provided for @settingsChoice24.
  ///
  /// In en, this message translates to:
  /// **'Monday'**
  String get settingsChoice24;

  /// No description provided for @settingsChoice25.
  ///
  /// In en, this message translates to:
  /// **'Tuesday'**
  String get settingsChoice25;

  /// No description provided for @settingsChoice26.
  ///
  /// In en, this message translates to:
  /// **'Wednesday'**
  String get settingsChoice26;

  /// No description provided for @settingsChoice27.
  ///
  /// In en, this message translates to:
  /// **'Thursday'**
  String get settingsChoice27;

  /// No description provided for @settingsChoice28.
  ///
  /// In en, this message translates to:
  /// **'Friday'**
  String get settingsChoice28;

  /// No description provided for @settingsChoice29.
  ///
  /// In en, this message translates to:
  /// **'Saturday'**
  String get settingsChoice29;

  /// No description provided for @settingsChoiceCustom.
  ///
  /// In en, this message translates to:
  /// **'Custom schedule'**
  String get settingsChoiceCustom;

  /// No description provided for @settingsCameraControls.
  ///
  /// In en, this message translates to:
  /// **'On the camera'**
  String get settingsCameraControls;

  /// Title of the camera's own settings index (Camera settings → On the camera): the camera's name first
  ///
  /// In en, this message translates to:
  /// **'{name}: advanced'**
  String settingsCameraAdvancedTitle(String name);

  /// No description provided for @settingsControlUnknown.
  ///
  /// In en, this message translates to:
  /// **'Setting'**
  String get settingsControlUnknown;

  /// No description provided for @settingsControlsUnsupported.
  ///
  /// In en, this message translates to:
  /// **'No supported controls'**
  String get settingsControlsUnsupported;

  /// No description provided for @settingsControlsOwner.
  ///
  /// In en, this message translates to:
  /// **'Owner or admin access needed'**
  String get settingsControlsOwner;

  /// No description provided for @settingsControlsSaved.
  ///
  /// In en, this message translates to:
  /// **'Camera updated'**
  String get settingsControlsSaved;

  /// No description provided for @settingsControlsChanged.
  ///
  /// In en, this message translates to:
  /// **'Setting changed. Reload and retry.'**
  String get settingsControlsChanged;

  /// No description provided for @settingsControlsRange.
  ///
  /// In en, this message translates to:
  /// **'{min} to {max}'**
  String settingsControlsRange(int min, int max);

  /// No description provided for @settingsControlsGiB.
  ///
  /// In en, this message translates to:
  /// **'{value} GiB'**
  String settingsControlsGiB(String value);

  /// No description provided for @settingsControlsYes.
  ///
  /// In en, this message translates to:
  /// **'Yes'**
  String get settingsControlsYes;

  /// No description provided for @settingsControlsNo.
  ///
  /// In en, this message translates to:
  /// **'No'**
  String get settingsControlsNo;

  /// No description provided for @settingsValueSeconds.
  ///
  /// In en, this message translates to:
  /// **'{value} seconds'**
  String settingsValueSeconds(String value);

  /// No description provided for @settingsValueMinutes.
  ///
  /// In en, this message translates to:
  /// **'{value} minutes'**
  String settingsValueMinutes(String value);

  /// No description provided for @settingsValueFps.
  ///
  /// In en, this message translates to:
  /// **'{value} fps'**
  String settingsValueFps(String value);

  /// No description provided for @settingsValueKbps.
  ///
  /// In en, this message translates to:
  /// **'{value} kbps'**
  String settingsValueKbps(String value);

  /// No description provided for @settingsValuePercent.
  ///
  /// In en, this message translates to:
  /// **'{value}%'**
  String settingsValuePercent(String value);

  /// No description provided for @settingsHomeAway.
  ///
  /// In en, this message translates to:
  /// **'Home & Away'**
  String get settingsHomeAway;

  /// No description provided for @settingsClipStorage.
  ///
  /// In en, this message translates to:
  /// **'Clip storage'**
  String get settingsClipStorage;

  /// No description provided for @settingsClipStorageHint.
  ///
  /// In en, this message translates to:
  /// **'Where clips go and how long they stay'**
  String get settingsClipStorageHint;

  /// No description provided for @settingsStorageSaveTo.
  ///
  /// In en, this message translates to:
  /// **'Save clips to'**
  String get settingsStorageSaveTo;

  /// No description provided for @settingsStorageHub.
  ///
  /// In en, this message translates to:
  /// **'Hub'**
  String get settingsStorageHub;

  /// No description provided for @settingsStorageFolder.
  ///
  /// In en, this message translates to:
  /// **'Folder'**
  String get settingsStorageFolder;

  /// No description provided for @settingsStorageBucket.
  ///
  /// In en, this message translates to:
  /// **'Bucket'**
  String get settingsStorageBucket;

  /// No description provided for @settingsStorageHubHelper.
  ///
  /// In en, this message translates to:
  /// **'Clips stay on the hub\'s disk'**
  String get settingsStorageHubHelper;

  /// No description provided for @settingsStorageFolderHelper.
  ///
  /// In en, this message translates to:
  /// **'A NAS folder mounted on the hub'**
  String get settingsStorageFolderHelper;

  /// No description provided for @settingsStorageBucketHelper.
  ///
  /// In en, this message translates to:
  /// **'Any S3-compatible bucket'**
  String get settingsStorageBucketHelper;

  /// No description provided for @settingsStoragePath.
  ///
  /// In en, this message translates to:
  /// **'Folder path'**
  String get settingsStoragePath;

  /// No description provided for @settingsStorageChoose.
  ///
  /// In en, this message translates to:
  /// **'Choose'**
  String get settingsStorageChoose;

  /// No description provided for @settingsStorageNone.
  ///
  /// In en, this message translates to:
  /// **'None'**
  String get settingsStorageNone;

  /// No description provided for @settingsStorageService.
  ///
  /// In en, this message translates to:
  /// **'Service'**
  String get settingsStorageService;

  /// No description provided for @settingsStorageServiceAws.
  ///
  /// In en, this message translates to:
  /// **'Amazon S3'**
  String get settingsStorageServiceAws;

  /// No description provided for @settingsStorageServiceR2.
  ///
  /// In en, this message translates to:
  /// **'Cloudflare R2'**
  String get settingsStorageServiceR2;

  /// No description provided for @settingsStorageServiceB2.
  ///
  /// In en, this message translates to:
  /// **'Backblaze B2'**
  String get settingsStorageServiceB2;

  /// No description provided for @settingsStorageServiceWasabi.
  ///
  /// In en, this message translates to:
  /// **'Wasabi'**
  String get settingsStorageServiceWasabi;

  /// No description provided for @settingsStorageServiceOther.
  ///
  /// In en, this message translates to:
  /// **'Other'**
  String get settingsStorageServiceOther;

  /// No description provided for @settingsStorageOtherHelper.
  ///
  /// In en, this message translates to:
  /// **'MinIO, a NAS\'s S3 app or another S3 service'**
  String get settingsStorageOtherHelper;

  /// No description provided for @settingsStorageAccount.
  ///
  /// In en, this message translates to:
  /// **'Account ID'**
  String get settingsStorageAccount;

  /// No description provided for @settingsStorageEndpoint.
  ///
  /// In en, this message translates to:
  /// **'Endpoint'**
  String get settingsStorageEndpoint;

  /// No description provided for @settingsStorageRegion.
  ///
  /// In en, this message translates to:
  /// **'Region'**
  String get settingsStorageRegion;

  /// No description provided for @settingsStorageBucketName.
  ///
  /// In en, this message translates to:
  /// **'Bucket name'**
  String get settingsStorageBucketName;

  /// No description provided for @settingsStoragePrefix.
  ///
  /// In en, this message translates to:
  /// **'Folder in bucket'**
  String get settingsStoragePrefix;

  /// No description provided for @settingsStorageAccessKey.
  ///
  /// In en, this message translates to:
  /// **'Access key'**
  String get settingsStorageAccessKey;

  /// No description provided for @settingsStorageSecretKey.
  ///
  /// In en, this message translates to:
  /// **'Secret key'**
  String get settingsStorageSecretKey;

  /// No description provided for @settingsStorageSecretSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get settingsStorageSecretSaved;

  /// No description provided for @settingsStorageSecretMissing.
  ///
  /// In en, this message translates to:
  /// **'Not set'**
  String get settingsStorageSecretMissing;

  /// No description provided for @settingsStorageKeep.
  ///
  /// In en, this message translates to:
  /// **'Keeping clips'**
  String get settingsStorageKeep;

  /// No description provided for @settingsStorageDeleteAfter.
  ///
  /// In en, this message translates to:
  /// **'Delete after'**
  String get settingsStorageDeleteAfter;

  /// No description provided for @settingsStorageHubCopy.
  ///
  /// In en, this message translates to:
  /// **'Keep a copy on the hub'**
  String get settingsStorageHubCopy;

  /// No description provided for @settingsStorageHubCopyHelper.
  ///
  /// In en, this message translates to:
  /// **'Older clips play from your folder or bucket'**
  String get settingsStorageHubCopyHelper;

  /// No description provided for @settingsStorageUntilCopied.
  ///
  /// In en, this message translates to:
  /// **'Until copied'**
  String get settingsStorageUntilCopied;

  /// No description provided for @settingsStorageDays.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 day} other{{count} days}}'**
  String settingsStorageDays(int count);

  /// No description provided for @settingsStorageSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get settingsStorageSaved;

  /// No description provided for @settingsStorageUnreachable.
  ///
  /// In en, this message translates to:
  /// **'Can\'t use that place'**
  String get settingsStorageUnreachable;

  /// No description provided for @settingsStorageCheck.
  ///
  /// In en, this message translates to:
  /// **'Check the path, bucket and keys'**
  String get settingsStorageCheck;

  /// No description provided for @settingsStorageCopying.
  ///
  /// In en, this message translates to:
  /// **'Copying'**
  String get settingsStorageCopying;

  /// No description provided for @settingsStorageCopied.
  ///
  /// In en, this message translates to:
  /// **'Copied'**
  String get settingsStorageCopied;

  /// No description provided for @settingsStorageWaiting.
  ///
  /// In en, this message translates to:
  /// **'Waiting'**
  String get settingsStorageWaiting;

  /// No description provided for @settingsStorageLastCopy.
  ///
  /// In en, this message translates to:
  /// **'Last copy'**
  String get settingsStorageLastCopy;

  /// No description provided for @settingsStorageNotYet.
  ///
  /// In en, this message translates to:
  /// **'Not yet'**
  String get settingsStorageNotYet;

  /// No description provided for @settingsStorageProblem.
  ///
  /// In en, this message translates to:
  /// **'Problem'**
  String get settingsStorageProblem;

  /// No description provided for @settingsStorageRetrying.
  ///
  /// In en, this message translates to:
  /// **'Retrying every 30 seconds'**
  String get settingsStorageRetrying;

  /// No description provided for @settingsStorageDisk.
  ///
  /// In en, this message translates to:
  /// **'Free space'**
  String get settingsStorageDisk;

  /// No description provided for @settingsStorageDiskOf.
  ///
  /// In en, this message translates to:
  /// **'of {total} on the hub'**
  String settingsStorageDiskOf(String total);

  /// No description provided for @settingsStorageClipsSize.
  ///
  /// In en, this message translates to:
  /// **'Clips on the hub'**
  String get settingsStorageClipsSize;

  /// No description provided for @settingsStoragePaused.
  ///
  /// In en, this message translates to:
  /// **'Recording paused'**
  String get settingsStoragePaused;

  /// No description provided for @settingsStoragePausedHelper.
  ///
  /// In en, this message translates to:
  /// **'The hub\'s disk is full'**
  String get settingsStoragePausedHelper;

  /// No description provided for @settingsStorageWhenFull.
  ///
  /// In en, this message translates to:
  /// **'When the disk is full'**
  String get settingsStorageWhenFull;

  /// No description provided for @settingsStorageDeleteOldest.
  ///
  /// In en, this message translates to:
  /// **'Delete oldest'**
  String get settingsStorageDeleteOldest;

  /// No description provided for @settingsStorageStopRecording.
  ///
  /// In en, this message translates to:
  /// **'Stop recording'**
  String get settingsStorageStopRecording;

  /// No description provided for @settingsStorageKeepFree.
  ///
  /// In en, this message translates to:
  /// **'Keep free'**
  String get settingsStorageKeepFree;

  /// No description provided for @settingsStoragePercent.
  ///
  /// In en, this message translates to:
  /// **'{n}%'**
  String settingsStoragePercent(int n);

  /// No description provided for @settingsStorageNeverSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved clips are never deleted'**
  String get settingsStorageNeverSaved;

  /// No description provided for @settingsHomeAwayNow.
  ///
  /// In en, this message translates to:
  /// **'Right now'**
  String get settingsHomeAwayNow;

  /// No description provided for @settingsHomeAwayPresence.
  ///
  /// In en, this message translates to:
  /// **'Presence'**
  String get settingsHomeAwayPresence;

  /// No description provided for @settingsHomeAwayShare.
  ///
  /// In en, this message translates to:
  /// **'Share this phone'**
  String get settingsHomeAwayShare;

  /// No description provided for @settingsHomeAwayShareHelper.
  ///
  /// In en, this message translates to:
  /// **'Uses your home Wi-Fi'**
  String get settingsHomeAwayShareHelper;

  /// No description provided for @settingsHomeAwayLocation.
  ///
  /// In en, this message translates to:
  /// **'Notice when I leave'**
  String get settingsHomeAwayLocation;

  /// No description provided for @settingsHomeAwayLocationHelper.
  ///
  /// In en, this message translates to:
  /// **'Uses location, even when closed'**
  String get settingsHomeAwayLocationHelper;

  /// No description provided for @settingsHomeAwayNotHome.
  ///
  /// In en, this message translates to:
  /// **'Turn this on at home'**
  String get settingsHomeAwayNotHome;

  /// No description provided for @settingsHomeAwayLocationDenied.
  ///
  /// In en, this message translates to:
  /// **'Allow location all the time'**
  String get settingsHomeAwayLocationDenied;

  /// No description provided for @settingsHomeAwayOpenSettings.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get settingsHomeAwayOpenSettings;

  /// No description provided for @settingsHomeAwayLocationOff.
  ///
  /// In en, this message translates to:
  /// **'Turn on location accuracy'**
  String get settingsHomeAwayLocationOff;

  /// No description provided for @settingsLocationDisclosureTitle.
  ///
  /// In en, this message translates to:
  /// **'Use location in background?'**
  String get settingsLocationDisclosureTitle;

  /// Google Play's prominent disclosure for background location: what is used, for what, and that it runs in the background. Keep all three.
  ///
  /// In en, this message translates to:
  /// **'Camstead uses your location to switch Home and Away, even when the app is closed or not in use.'**
  String get settingsLocationDisclosureBody;

  /// No description provided for @settingsLocationDisclosureKept.
  ///
  /// In en, this message translates to:
  /// **'Only home or away is sent'**
  String get settingsLocationDisclosureKept;

  /// No description provided for @settingsLocationDisclosureOff.
  ///
  /// In en, this message translates to:
  /// **'Turn it off here anytime'**
  String get settingsLocationDisclosureOff;

  /// No description provided for @settingsLocationDisclosureNotNow.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get settingsLocationDisclosureNotNow;

  /// No description provided for @settingsHomeAwayHousehold.
  ///
  /// In en, this message translates to:
  /// **'Follow the household'**
  String get settingsHomeAwayHousehold;

  /// No description provided for @settingsHomeAwayHouseholdHelper.
  ///
  /// In en, this message translates to:
  /// **'Away when everyone has left'**
  String get settingsHomeAwayHouseholdHelper;

  /// No description provided for @settingsHomeAwaySchedule.
  ///
  /// In en, this message translates to:
  /// **'Schedule'**
  String get settingsHomeAwaySchedule;

  /// No description provided for @settingsHomeAwayAddRule.
  ///
  /// In en, this message translates to:
  /// **'Add rule'**
  String get settingsHomeAwayAddRule;

  /// No description provided for @settingsHomeAwayNoRules.
  ///
  /// In en, this message translates to:
  /// **'No rules yet'**
  String get settingsHomeAwayNoRules;

  /// No description provided for @settingsHomeAwayTimeZone.
  ///
  /// In en, this message translates to:
  /// **'Time zone'**
  String get settingsHomeAwayTimeZone;

  /// No description provided for @settingsHomeAwayUseZoneTitle.
  ///
  /// In en, this message translates to:
  /// **'Use this device\'s zone?'**
  String get settingsHomeAwayUseZoneTitle;

  /// No description provided for @settingsHomeAwayUseZone.
  ///
  /// In en, this message translates to:
  /// **'Use it'**
  String get settingsHomeAwayUseZone;

  /// No description provided for @settingsHomeAwayOwnerOnly.
  ///
  /// In en, this message translates to:
  /// **'Only owners and admins change these'**
  String get settingsHomeAwayOwnerOnly;

  /// No description provided for @settingsHomeAwaySaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get settingsHomeAwaySaved;

  /// No description provided for @settingsHomeAwayNewRule.
  ///
  /// In en, this message translates to:
  /// **'New rule'**
  String get settingsHomeAwayNewRule;

  /// No description provided for @settingsHomeAwayEditRule.
  ///
  /// In en, this message translates to:
  /// **'Edit rule'**
  String get settingsHomeAwayEditRule;

  /// No description provided for @settingsHomeAwaySwitchTo.
  ///
  /// In en, this message translates to:
  /// **'Switch to'**
  String get settingsHomeAwaySwitchTo;

  /// No description provided for @settingsHomeAwayDays.
  ///
  /// In en, this message translates to:
  /// **'Days'**
  String get settingsHomeAwayDays;

  /// No description provided for @settingsHomeAwayStarts.
  ///
  /// In en, this message translates to:
  /// **'Starts'**
  String get settingsHomeAwayStarts;

  /// No description provided for @settingsHomeAwayEnds.
  ///
  /// In en, this message translates to:
  /// **'Ends'**
  String get settingsHomeAwayEnds;

  /// No description provided for @settingsHomeAwayDeleteRule.
  ///
  /// In en, this message translates to:
  /// **'Delete rule'**
  String get settingsHomeAwayDeleteRule;

  /// No description provided for @settingsHomeAwayEveryDay.
  ///
  /// In en, this message translates to:
  /// **'Every day'**
  String get settingsHomeAwayEveryDay;

  /// No description provided for @settingsHomeAwayWeekdays.
  ///
  /// In en, this message translates to:
  /// **'Weekdays'**
  String get settingsHomeAwayWeekdays;

  /// No description provided for @settingsHomeAwayWeekends.
  ///
  /// In en, this message translates to:
  /// **'Weekends'**
  String get settingsHomeAwayWeekends;

  /// No description provided for @settingsHomeAwayRange.
  ///
  /// In en, this message translates to:
  /// **'{start} to {end}'**
  String settingsHomeAwayRange(String start, String end);

  /// No description provided for @settingsHomeAwayNextDay.
  ///
  /// In en, this message translates to:
  /// **'{time} next day'**
  String settingsHomeAwayNextDay(String time);

  /// No description provided for @settingsPrivacy.
  ///
  /// In en, this message translates to:
  /// **'Privacy policy'**
  String get settingsPrivacy;

  /// No description provided for @settingsTerms.
  ///
  /// In en, this message translates to:
  /// **'Terms of service'**
  String get settingsTerms;

  /// No description provided for @settingsSupport.
  ///
  /// In en, this message translates to:
  /// **'Support'**
  String get settingsSupport;

  /// No description provided for @settingsPhoneHubFootnote.
  ///
  /// In en, this message translates to:
  /// **'Cameras run only while Camstead is open.'**
  String get settingsPhoneHubFootnote;

  /// No description provided for @settingsPhoneForgetTitle.
  ///
  /// In en, this message translates to:
  /// **'Remove phone setup?'**
  String get settingsPhoneForgetTitle;

  /// No description provided for @settingsPhoneForgetHelper.
  ///
  /// In en, this message translates to:
  /// **'Deletes this phone\'s cameras, passwords and clips'**
  String get settingsPhoneForgetHelper;

  /// No description provided for @settingsPhoneForget.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get settingsPhoneForget;

  /// No description provided for @settingsMoveToHub.
  ///
  /// In en, this message translates to:
  /// **'Add a hub'**
  String get settingsMoveToHub;

  /// No description provided for @settingsMoveCameras.
  ///
  /// In en, this message translates to:
  /// **'Move cameras'**
  String get settingsMoveCameras;

  /// No description provided for @settingsMoveCamerasLeft.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camera still on this phone} other{{count} cameras still on this phone}}'**
  String settingsMoveCamerasLeft(int count);

  /// Settings → Hub on the hub inside the app (Android): this phone, kept at home, becomes the hub other phones use.
  ///
  /// In en, this message translates to:
  /// **'Use as hub'**
  String get settingsUseAsHub;

  /// No description provided for @settingsUseAsHubTitle.
  ///
  /// In en, this message translates to:
  /// **'Make this phone the hub?'**
  String get settingsUseAsHubTitle;

  /// No description provided for @settingsUseAsHubHelper.
  ///
  /// In en, this message translates to:
  /// **'Keep it plugged in at home.'**
  String get settingsUseAsHubHelper;

  /// No description provided for @settingsUseAsHubOffTitle.
  ///
  /// In en, this message translates to:
  /// **'Stop using as hub?'**
  String get settingsUseAsHubOffTitle;

  /// No description provided for @settingsUseAsHubOffHelper.
  ///
  /// In en, this message translates to:
  /// **'Other phones lose these cameras.'**
  String get settingsUseAsHubOffHelper;

  /// No description provided for @settingsUseAsHubDone.
  ///
  /// In en, this message translates to:
  /// **'This phone is the hub'**
  String get settingsUseAsHubDone;

  /// No description provided for @settingsUseAsHubFootnote.
  ///
  /// In en, this message translates to:
  /// **'Keep this phone plugged in and on Wi-Fi.'**
  String get settingsUseAsHubFootnote;

  /// No description provided for @settingsTurnOn.
  ///
  /// In en, this message translates to:
  /// **'Turn on'**
  String get settingsTurnOn;

  /// No description provided for @settingsTurnOff.
  ///
  /// In en, this message translates to:
  /// **'Turn off'**
  String get settingsTurnOff;

  /// No description provided for @settingsOn.
  ///
  /// In en, this message translates to:
  /// **'On'**
  String get settingsOn;

  /// No description provided for @settingsOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get settingsOff;

  /// No description provided for @settingsBattery.
  ///
  /// In en, this message translates to:
  /// **'Battery'**
  String get settingsBattery;

  /// No description provided for @settingsBatteryUnrestricted.
  ///
  /// In en, this message translates to:
  /// **'Unrestricted'**
  String get settingsBatteryUnrestricted;

  /// No description provided for @settingsBatteryOptimized.
  ///
  /// In en, this message translates to:
  /// **'Optimized'**
  String get settingsBatteryOptimized;

  /// Settings → Hub on the phone's own hub: cameras send their alerts through Camstead cloud while away.
  ///
  /// In en, this message translates to:
  /// **'Away alerts'**
  String get settingsAwayAlerts;

  /// No description provided for @settingsAwayAlertsTitle.
  ///
  /// In en, this message translates to:
  /// **'Send away alerts?'**
  String get settingsAwayAlertsTitle;

  /// No description provided for @settingsAwayAlertsHelper.
  ///
  /// In en, this message translates to:
  /// **'Cameras send them through Camstead cloud.'**
  String get settingsAwayAlertsHelper;

  /// No description provided for @settingsAwayAlertsOn.
  ///
  /// In en, this message translates to:
  /// **'Away alerts are on'**
  String get settingsAwayAlertsOn;

  /// No description provided for @settingsAwayAlertsHome.
  ///
  /// In en, this message translates to:
  /// **'Paused at home'**
  String get settingsAwayAlertsHome;

  /// No description provided for @settingsAwayAlertsNoPhone.
  ///
  /// In en, this message translates to:
  /// **'Allow notifications first'**
  String get settingsAwayAlertsNoPhone;

  /// No description provided for @settingsAwayAlertsFailed.
  ///
  /// In en, this message translates to:
  /// **'Trying again'**
  String get settingsAwayAlertsFailed;

  /// No description provided for @settingsAwayAlertsUnsupported.
  ///
  /// In en, this message translates to:
  /// **'These cameras can\'t send them'**
  String get settingsAwayAlertsUnsupported;

  /// No description provided for @settingsQuietHours.
  ///
  /// In en, this message translates to:
  /// **'Quiet hours'**
  String get settingsQuietHours;

  /// No description provided for @settingsQuietHoursHelper.
  ///
  /// In en, this message translates to:
  /// **'No alerts at these times'**
  String get settingsQuietHoursHelper;

  /// Settings → Alerts, phones: the sound a doorbell ring plays on this phone, Default or a file the person picked (ADR 0119). Also the sheet's headline.
  ///
  /// In en, this message translates to:
  /// **'Ring sound'**
  String get settingsRingSound;

  /// No description provided for @settingsRingSoundHelper.
  ///
  /// In en, this message translates to:
  /// **'On this phone only'**
  String get settingsRingSoundHelper;

  /// The ring sound without a file: the phone's ringtone on Android, the alert sound on iOS.
  ///
  /// In en, this message translates to:
  /// **'Default'**
  String get settingsRingSoundDefault;

  /// No description provided for @settingsRingSoundChoose.
  ///
  /// In en, this message translates to:
  /// **'Choose file'**
  String get settingsRingSoundChoose;

  /// No description provided for @settingsRingSoundPlay.
  ///
  /// In en, this message translates to:
  /// **'Play'**
  String get settingsRingSoundPlay;

  /// No description provided for @settingsRingSoundStop.
  ///
  /// In en, this message translates to:
  /// **'Stop'**
  String get settingsRingSoundStop;

  /// Toast after picking a file longer than the limit: only its start is kept.
  ///
  /// In en, this message translates to:
  /// **'Rings with its first {seconds} seconds'**
  String settingsRingSoundTrimmed(int seconds);

  /// No description provided for @settingsRingSoundUnsupported.
  ///
  /// In en, this message translates to:
  /// **'Can\'t play this file'**
  String get settingsRingSoundUnsupported;

  /// No description provided for @settingsRingSoundFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t use this file'**
  String get settingsRingSoundFailed;

  /// No description provided for @shareDeviceCanSee.
  ///
  /// In en, this message translates to:
  /// **'Can see'**
  String get shareDeviceCanSee;

  /// No description provided for @shareDeviceLive.
  ///
  /// In en, this message translates to:
  /// **'Live view'**
  String get shareDeviceLive;

  /// No description provided for @shareDeviceLiveHint.
  ///
  /// In en, this message translates to:
  /// **'Watch, pan and talk'**
  String get shareDeviceLiveHint;

  /// No description provided for @shareDeviceHistory.
  ///
  /// In en, this message translates to:
  /// **'History'**
  String get shareDeviceHistory;

  /// No description provided for @shareDeviceHistoryHint.
  ///
  /// In en, this message translates to:
  /// **'Clips, events and alerts'**
  String get shareDeviceHistoryHint;

  /// No description provided for @shareDeviceLiveOnly.
  ///
  /// In en, this message translates to:
  /// **'Live only'**
  String get shareDeviceLiveOnly;

  /// No description provided for @shareDeviceHistoryOnly.
  ///
  /// In en, this message translates to:
  /// **'History only'**
  String get shareDeviceHistoryOnly;

  /// No description provided for @shareDeviceLiveOnlyHelper.
  ///
  /// In en, this message translates to:
  /// **'No clips, events or alerts for them'**
  String get shareDeviceLiveOnlyHelper;

  /// No description provided for @shareDeviceHistoryOnlyHelper.
  ///
  /// In en, this message translates to:
  /// **'No live view or doorbell rings for them'**
  String get shareDeviceHistoryOnlyHelper;

  /// No description provided for @shareDeviceDay.
  ///
  /// In en, this message translates to:
  /// **'24 hours'**
  String get shareDeviceDay;

  /// No description provided for @shareDeviceWeek.
  ///
  /// In en, this message translates to:
  /// **'A week'**
  String get shareDeviceWeek;

  /// No description provided for @shareDevicePickDate.
  ///
  /// In en, this message translates to:
  /// **'Pick date'**
  String get shareDevicePickDate;

  /// No description provided for @shareDeviceEndsHelper.
  ///
  /// In en, this message translates to:
  /// **'Their access ends by itself'**
  String get shareDeviceEndsHelper;

  /// No description provided for @shareDeviceLastSeen.
  ///
  /// In en, this message translates to:
  /// **'Last seen'**
  String get shareDeviceLastSeen;

  /// No description provided for @shareDeviceNotYet.
  ///
  /// In en, this message translates to:
  /// **'Not yet'**
  String get shareDeviceNotYet;

  /// No description provided for @shareDevicePaired.
  ///
  /// In en, this message translates to:
  /// **'Paired'**
  String get shareDevicePaired;

  /// No description provided for @shareDeviceWatching.
  ///
  /// In en, this message translates to:
  /// **'Watching now'**
  String get shareDeviceWatching;

  /// No description provided for @shareDeviceWatchingNow.
  ///
  /// In en, this message translates to:
  /// **'Watching now'**
  String get shareDeviceWatchingNow;

  /// No description provided for @shareDeviceLiveOff.
  ///
  /// In en, this message translates to:
  /// **'Live view is off'**
  String get shareDeviceLiveOff;

  /// No description provided for @shareDeviceLiveOffHelper.
  ///
  /// In en, this message translates to:
  /// **'The hub\'s owner turned it off for you'**
  String get shareDeviceLiveOffHelper;

  /// No description provided for @shareDeviceHistoryOff.
  ///
  /// In en, this message translates to:
  /// **'History is off'**
  String get shareDeviceHistoryOff;

  /// No description provided for @shareDeviceHistoryOffHelper.
  ///
  /// In en, this message translates to:
  /// **'The hub\'s owner turned it off for you'**
  String get shareDeviceHistoryOffHelper;

  /// No description provided for @shareDeviceErrorLiveOff.
  ///
  /// In en, this message translates to:
  /// **'Live view is off for this device'**
  String get shareDeviceErrorLiveOff;

  /// No description provided for @shareDeviceErrorHistoryOff.
  ///
  /// In en, this message translates to:
  /// **'History is off for this device'**
  String get shareDeviceErrorHistoryOff;

  /// No description provided for @shareDeviceNeedsOne.
  ///
  /// In en, this message translates to:
  /// **'Allow live view or history'**
  String get shareDeviceNeedsOne;

  /// No description provided for @sharingRoleOwner.
  ///
  /// In en, this message translates to:
  /// **'Owner'**
  String get sharingRoleOwner;

  /// No description provided for @sharingRoleAdmin.
  ///
  /// In en, this message translates to:
  /// **'Admin'**
  String get sharingRoleAdmin;

  /// No description provided for @sharingRoleMember.
  ///
  /// In en, this message translates to:
  /// **'Member'**
  String get sharingRoleMember;

  /// No description provided for @sharingRoleViewer.
  ///
  /// In en, this message translates to:
  /// **'Viewer'**
  String get sharingRoleViewer;

  /// No description provided for @sharingRoleGuest.
  ///
  /// In en, this message translates to:
  /// **'Guest'**
  String get sharingRoleGuest;

  /// No description provided for @sharingRoleOwnerHelper.
  ///
  /// In en, this message translates to:
  /// **'Everything, including people'**
  String get sharingRoleOwnerHelper;

  /// No description provided for @sharingRoleAdminHelper.
  ///
  /// In en, this message translates to:
  /// **'Cameras, people and settings'**
  String get sharingRoleAdminHelper;

  /// No description provided for @sharingRoleMemberHelper.
  ///
  /// In en, this message translates to:
  /// **'Watch and control cameras'**
  String get sharingRoleMemberHelper;

  /// No description provided for @sharingRoleViewerHelper.
  ///
  /// In en, this message translates to:
  /// **'Watch only'**
  String get sharingRoleViewerHelper;

  /// No description provided for @sharingRoleGuestHelper.
  ///
  /// In en, this message translates to:
  /// **'Watch, for a set time'**
  String get sharingRoleGuestHelper;

  /// No description provided for @sharingRole.
  ///
  /// In en, this message translates to:
  /// **'Role'**
  String get sharingRole;

  /// No description provided for @sharingCameras.
  ///
  /// In en, this message translates to:
  /// **'Cameras'**
  String get sharingCameras;

  /// No description provided for @sharingGroups.
  ///
  /// In en, this message translates to:
  /// **'Groups'**
  String get sharingGroups;

  /// No description provided for @sharingAllCameras.
  ///
  /// In en, this message translates to:
  /// **'All cameras'**
  String get sharingAllCameras;

  /// No description provided for @sharingAllCamerasHelper.
  ///
  /// In en, this message translates to:
  /// **'Including ones added later'**
  String get sharingAllCamerasHelper;

  /// No description provided for @sharingPickHelper.
  ///
  /// In en, this message translates to:
  /// **'A group shares cameras added later'**
  String get sharingPickHelper;

  /// No description provided for @sharingNothingPicked.
  ///
  /// In en, this message translates to:
  /// **'Pick at least one camera'**
  String get sharingNothingPicked;

  /// No description provided for @sharingChooseCameras.
  ///
  /// In en, this message translates to:
  /// **'Choose cameras'**
  String get sharingChooseCameras;

  /// No description provided for @sharingScopeCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{No cameras} =1{1 camera} other{{count} cameras}}'**
  String sharingScopeCount(int count);

  /// No description provided for @sharingGuest.
  ///
  /// In en, this message translates to:
  /// **'Guest access'**
  String get sharingGuest;

  /// No description provided for @sharingGuestEnds.
  ///
  /// In en, this message translates to:
  /// **'Ends'**
  String get sharingGuestEnds;

  /// No description provided for @sharingGuestHours.
  ///
  /// In en, this message translates to:
  /// **'Set hours'**
  String get sharingGuestHours;

  /// No description provided for @sharingGuestHoursHelper.
  ///
  /// In en, this message translates to:
  /// **'Only on these days and times'**
  String get sharingGuestHoursHelper;

  /// No description provided for @sharingGuestDays.
  ///
  /// In en, this message translates to:
  /// **'Days'**
  String get sharingGuestDays;

  /// No description provided for @sharingGuestFrom.
  ///
  /// In en, this message translates to:
  /// **'From'**
  String get sharingGuestFrom;

  /// No description provided for @sharingGuestTo.
  ///
  /// In en, this message translates to:
  /// **'To'**
  String get sharingGuestTo;

  /// No description provided for @sharingGuestUntil.
  ///
  /// In en, this message translates to:
  /// **'Until {date}'**
  String sharingGuestUntil(String date);

  /// No description provided for @sharingInvite.
  ///
  /// In en, this message translates to:
  /// **'Invite'**
  String get sharingInvite;

  /// No description provided for @sharingInviteTitle.
  ///
  /// In en, this message translates to:
  /// **'Invite someone'**
  String get sharingInviteTitle;

  /// No description provided for @sharingInviteLasts.
  ///
  /// In en, this message translates to:
  /// **'Link works for'**
  String get sharingInviteLasts;

  /// No description provided for @sharingLastsHour.
  ///
  /// In en, this message translates to:
  /// **'1 hour'**
  String get sharingLastsHour;

  /// No description provided for @sharingLastsDay.
  ///
  /// In en, this message translates to:
  /// **'1 day'**
  String get sharingLastsDay;

  /// No description provided for @sharingLastsWeek.
  ///
  /// In en, this message translates to:
  /// **'7 days'**
  String get sharingLastsWeek;

  /// No description provided for @sharingInviteCreate.
  ///
  /// In en, this message translates to:
  /// **'Create link'**
  String get sharingInviteCreate;

  /// No description provided for @sharingInviteScan.
  ///
  /// In en, this message translates to:
  /// **'Scan it, or send the link'**
  String get sharingInviteScan;

  /// No description provided for @sharingInviteExpires.
  ///
  /// In en, this message translates to:
  /// **'Works once, until {time}'**
  String sharingInviteExpires(String time);

  /// No description provided for @sharingInviteAnother.
  ///
  /// In en, this message translates to:
  /// **'New link'**
  String get sharingInviteAnother;

  /// No description provided for @sharingPeople.
  ///
  /// In en, this message translates to:
  /// **'People'**
  String get sharingPeople;

  /// No description provided for @sharingYou.
  ///
  /// In en, this message translates to:
  /// **'You'**
  String get sharingYou;

  /// No description provided for @sharingOutsideHours.
  ///
  /// In en, this message translates to:
  /// **'Outside hours'**
  String get sharingOutsideHours;

  /// No description provided for @sharingSave.
  ///
  /// In en, this message translates to:
  /// **'Save'**
  String get sharingSave;

  /// No description provided for @sharingSaved.
  ///
  /// In en, this message translates to:
  /// **'Access saved'**
  String get sharingSaved;

  /// No description provided for @sharingRemove.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get sharingRemove;

  /// No description provided for @sharingRemoveTitle.
  ///
  /// In en, this message translates to:
  /// **'Remove {name}?'**
  String sharingRemoveTitle(String name);

  /// No description provided for @sharingRemoveHelper.
  ///
  /// In en, this message translates to:
  /// **'Their device loses access at once'**
  String get sharingRemoveHelper;

  /// No description provided for @sharingMakeOwner.
  ///
  /// In en, this message translates to:
  /// **'Make owner'**
  String get sharingMakeOwner;

  /// No description provided for @sharingMakeOwnerTitle.
  ///
  /// In en, this message translates to:
  /// **'Make {name} the owner?'**
  String sharingMakeOwnerTitle(String name);

  /// No description provided for @sharingMakeOwnerHelper.
  ///
  /// In en, this message translates to:
  /// **'You\'ll stay as an admin'**
  String get sharingMakeOwnerHelper;

  /// No description provided for @sharingOwnerChanged.
  ///
  /// In en, this message translates to:
  /// **'Ownership handed over'**
  String get sharingOwnerChanged;

  /// No description provided for @sharingGroupsTitle.
  ///
  /// In en, this message translates to:
  /// **'Groups'**
  String get sharingGroupsTitle;

  /// No description provided for @sharingGroupsEmpty.
  ///
  /// In en, this message translates to:
  /// **'No groups yet'**
  String get sharingGroupsEmpty;

  /// No description provided for @sharingGroupsEmptyHelper.
  ///
  /// In en, this message translates to:
  /// **'Group cameras to share them together'**
  String get sharingGroupsEmptyHelper;

  /// No description provided for @sharingNewGroup.
  ///
  /// In en, this message translates to:
  /// **'New group'**
  String get sharingNewGroup;

  /// No description provided for @sharingEditGroup.
  ///
  /// In en, this message translates to:
  /// **'Edit group'**
  String get sharingEditGroup;

  /// No description provided for @sharingGroupName.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get sharingGroupName;

  /// No description provided for @sharingGroupNameHint.
  ///
  /// In en, this message translates to:
  /// **'Outside'**
  String get sharingGroupNameHint;

  /// No description provided for @sharingDeleteGroup.
  ///
  /// In en, this message translates to:
  /// **'Delete group'**
  String get sharingDeleteGroup;

  /// No description provided for @sharingDeleteGroupTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete {name}?'**
  String sharingDeleteGroupTitle(String name);

  /// No description provided for @sharingDeleteGroupHelper.
  ///
  /// In en, this message translates to:
  /// **'Its cameras stay. Sharing through it ends'**
  String get sharingDeleteGroupHelper;

  /// No description provided for @sharingGroupSaved.
  ///
  /// In en, this message translates to:
  /// **'Group saved'**
  String get sharingGroupSaved;

  /// No description provided for @sharingGroupDeleted.
  ///
  /// In en, this message translates to:
  /// **'Group deleted'**
  String get sharingGroupDeleted;

  /// No description provided for @sharingNameTaken.
  ///
  /// In en, this message translates to:
  /// **'That name is taken'**
  String get sharingNameTaken;

  /// No description provided for @sharingOtherCameras.
  ///
  /// In en, this message translates to:
  /// **'Other cameras'**
  String get sharingOtherCameras;

  /// No description provided for @sharingBackAt.
  ///
  /// In en, this message translates to:
  /// **'Back at {time}'**
  String sharingBackAt(String time);

  /// No description provided for @sharingBackAtHelper.
  ///
  /// In en, this message translates to:
  /// **'Your access starts again then'**
  String get sharingBackAtHelper;

  /// No description provided for @sharingPaused.
  ///
  /// In en, this message translates to:
  /// **'Access paused'**
  String get sharingPaused;

  /// No description provided for @sharingPausedHelper.
  ///
  /// In en, this message translates to:
  /// **'Ask the owner for more time'**
  String get sharingPausedHelper;

  /// ADR 0068, Add camera → SimpliSafe: the helper under the email field; the owner types the password on SimpliSafe's own sign-in page, never in the app. One line
  ///
  /// In en, this message translates to:
  /// **'Your password goes only to {maker}'**
  String simplisafePasswordOnPage(String maker);

  /// The step after the email: SimpliSafe's sign-in page works only in a computer's browser (a phone hands its last address to SimpliSafe's app). Headline, at most 5 words
  ///
  /// In en, this message translates to:
  /// **'Sign in on a computer'**
  String get simplisafeConsentTitle;

  /// Under simplisafeConsentTitle: open the link in a computer's browser, sign in, then copy the address it ends on (com.simplisafe.mobile://…, shown in the browser's console) and paste it here. One line
  ///
  /// In en, this message translates to:
  /// **'Open the link there, then paste where it ends'**
  String get simplisafeConsentLine;

  /// Button: sends SimpliSafe's sign-in link to a computer through the phone's share sheet. At most 2 words
  ///
  /// In en, this message translates to:
  /// **'Share link'**
  String get simplisafeShare;

  /// Button: copies SimpliSafe's sign-in link. At most 2 words
  ///
  /// In en, this message translates to:
  /// **'Copy link'**
  String get simplisafeCopy;

  /// Toast after simplisafeCopy
  ///
  /// In en, this message translates to:
  /// **'Link copied'**
  String get simplisafeCopied;

  /// ADR 0068: one more line in the first live view's question (Video through SimpliSafe): SimpliSafe's plans page lists live view even without a plan. One line
  ///
  /// In en, this message translates to:
  /// **'No SimpliSafe plan needed for live view'**
  String get simplisafePlanNote;

  /// No description provided for @sirenTitle.
  ///
  /// In en, this message translates to:
  /// **'Siren'**
  String get sirenTitle;

  /// No description provided for @sirenHint.
  ///
  /// In en, this message translates to:
  /// **'Alarms, volume and schedule'**
  String get sirenHint;

  /// No description provided for @sirenUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This camera has no siren'**
  String get sirenUnsupported;

  /// No description provided for @sirenAlarm.
  ///
  /// In en, this message translates to:
  /// **'Sound on alarms'**
  String get sirenAlarm;

  /// No description provided for @sirenAlarmHint.
  ///
  /// In en, this message translates to:
  /// **'When a detection below happens'**
  String get sirenAlarmHint;

  /// No description provided for @sirenVolume.
  ///
  /// In en, this message translates to:
  /// **'Volume'**
  String get sirenVolume;

  /// No description provided for @sirenVolumeHint.
  ///
  /// In en, this message translates to:
  /// **'Also the speaker\'s volume'**
  String get sirenVolumeHint;

  /// No description provided for @sirenPlays.
  ///
  /// In en, this message translates to:
  /// **'Plays'**
  String get sirenPlays;

  /// No description provided for @sirenPlaysValue.
  ///
  /// In en, this message translates to:
  /// **'{n, plural, =1{Once} other{{n} times}}'**
  String sirenPlaysValue(int n);

  /// No description provided for @sirenPlaysHint.
  ///
  /// In en, this message translates to:
  /// **'When sounded from this app'**
  String get sirenPlaysHint;

  /// No description provided for @sirenWhen.
  ///
  /// In en, this message translates to:
  /// **'When it sounds'**
  String get sirenWhen;

  /// No description provided for @sirenAlways.
  ///
  /// In en, this message translates to:
  /// **'Always'**
  String get sirenAlways;

  /// No description provided for @sirenNever.
  ///
  /// In en, this message translates to:
  /// **'Never'**
  String get sirenNever;

  /// No description provided for @sirenHours.
  ///
  /// In en, this message translates to:
  /// **'{n} h a week'**
  String sirenHours(int n);

  /// No description provided for @sirenNoAlarms.
  ///
  /// In en, this message translates to:
  /// **'No alarm settings on this camera'**
  String get sirenNoAlarms;

  /// No description provided for @sirenScheduleTitle.
  ///
  /// In en, this message translates to:
  /// **'{kind} alarm hours'**
  String sirenScheduleTitle(String kind);

  /// No description provided for @sirenScheduleHelper.
  ///
  /// In en, this message translates to:
  /// **'Tap or drag the hours'**
  String get sirenScheduleHelper;

  /// No description provided for @sirenScheduleAll.
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get sirenScheduleAll;

  /// No description provided for @sirenScheduleNone.
  ///
  /// In en, this message translates to:
  /// **'None'**
  String get sirenScheduleNone;

  /// No description provided for @sirenSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get sirenSaved;

  /// No description provided for @sirenChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed elsewhere. Showing the latest'**
  String get sirenChanged;

  /// No description provided for @sirenSilent.
  ///
  /// In en, this message translates to:
  /// **'Nothing plays while you change these'**
  String get sirenSilent;

  /// No description provided for @smartLinkingAddTrigger.
  ///
  /// In en, this message translates to:
  /// **'Add trigger'**
  String get smartLinkingAddTrigger;

  /// No description provided for @smartLinkingAnyOf.
  ///
  /// In en, this message translates to:
  /// **'Any of'**
  String get smartLinkingAnyOf;

  /// No description provided for @smartLinkingAllOf.
  ///
  /// In en, this message translates to:
  /// **'All of'**
  String get smartLinkingAllOf;

  /// No description provided for @smartLinkingAnyHint.
  ///
  /// In en, this message translates to:
  /// **'Any one of them runs it'**
  String get smartLinkingAnyHint;

  /// No description provided for @smartLinkingAllHint.
  ///
  /// In en, this message translates to:
  /// **'Each of them, close together'**
  String get smartLinkingAllHint;

  /// No description provided for @smartLinkingWithin.
  ///
  /// In en, this message translates to:
  /// **'Within'**
  String get smartLinkingWithin;

  /// No description provided for @smartLinkingInOrder.
  ///
  /// In en, this message translates to:
  /// **'In order'**
  String get smartLinkingInOrder;

  /// No description provided for @smartLinkingInOrderHint.
  ///
  /// In en, this message translates to:
  /// **'Each after the one before'**
  String get smartLinkingInOrderHint;

  /// No description provided for @smartLinkingFirst.
  ///
  /// In en, this message translates to:
  /// **'First'**
  String get smartLinkingFirst;

  /// No description provided for @smartLinkingThen.
  ///
  /// In en, this message translates to:
  /// **'Then'**
  String get smartLinkingThen;

  /// No description provided for @smartLinkingTriggerTitle.
  ///
  /// In en, this message translates to:
  /// **'Trigger'**
  String get smartLinkingTriggerTitle;

  /// No description provided for @smartLinkingRemove.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get smartLinkingRemove;

  /// No description provided for @smartLinkingSummaryAny.
  ///
  /// In en, this message translates to:
  /// **'Any of: {list}'**
  String smartLinkingSummaryAny(String list);

  /// No description provided for @smartLinkingSummaryAll.
  ///
  /// In en, this message translates to:
  /// **'All within {within}: {list}'**
  String smartLinkingSummaryAll(String within, String list);

  /// No description provided for @smartLinkingSummaryInOrder.
  ///
  /// In en, this message translates to:
  /// **'In order within {within}: {list}'**
  String smartLinkingSummaryInOrder(String within, String list);

  /// No description provided for @smartLinkingAddCondition.
  ///
  /// In en, this message translates to:
  /// **'Add condition'**
  String get smartLinkingAddCondition;

  /// No description provided for @smartLinkingConditionTitle.
  ///
  /// In en, this message translates to:
  /// **'Another camera'**
  String get smartLinkingConditionTitle;

  /// No description provided for @smartLinkingConditionHint.
  ///
  /// In en, this message translates to:
  /// **'Only while it\'s in this state'**
  String get smartLinkingConditionHint;

  /// No description provided for @smartLinkingState.
  ///
  /// In en, this message translates to:
  /// **'Is'**
  String get smartLinkingState;

  /// No description provided for @smartLinkingSaw.
  ///
  /// In en, this message translates to:
  /// **'Saw'**
  String get smartLinkingSaw;

  /// No description provided for @smartLinkingLately.
  ///
  /// In en, this message translates to:
  /// **'In the last'**
  String get smartLinkingLately;

  /// No description provided for @smartLinkingStatePrivacyOn.
  ///
  /// In en, this message translates to:
  /// **'Privacy on'**
  String get smartLinkingStatePrivacyOn;

  /// No description provided for @smartLinkingStatePrivacyOff.
  ///
  /// In en, this message translates to:
  /// **'Privacy off'**
  String get smartLinkingStatePrivacyOff;

  /// No description provided for @smartLinkingStateOnline.
  ///
  /// In en, this message translates to:
  /// **'Online'**
  String get smartLinkingStateOnline;

  /// No description provided for @smartLinkingStateOffline.
  ///
  /// In en, this message translates to:
  /// **'Offline'**
  String get smartLinkingStateOffline;

  /// No description provided for @smartLinkingStateSeen.
  ///
  /// In en, this message translates to:
  /// **'Saw'**
  String get smartLinkingStateSeen;

  /// No description provided for @smartLinkingStateNotSeen.
  ///
  /// In en, this message translates to:
  /// **'Didn\'t see'**
  String get smartLinkingStateNotSeen;

  /// No description provided for @smartLinkingStateOther.
  ///
  /// In en, this message translates to:
  /// **'Other state'**
  String get smartLinkingStateOther;

  /// No description provided for @smartLinkingCondPrivacyOn.
  ///
  /// In en, this message translates to:
  /// **'{camera}: privacy on'**
  String smartLinkingCondPrivacyOn(String camera);

  /// No description provided for @smartLinkingCondPrivacyOff.
  ///
  /// In en, this message translates to:
  /// **'{camera}: privacy off'**
  String smartLinkingCondPrivacyOff(String camera);

  /// No description provided for @smartLinkingCondOnline.
  ///
  /// In en, this message translates to:
  /// **'{camera} online'**
  String smartLinkingCondOnline(String camera);

  /// No description provided for @smartLinkingCondOffline.
  ///
  /// In en, this message translates to:
  /// **'{camera} offline'**
  String smartLinkingCondOffline(String camera);

  /// No description provided for @smartLinkingCondSeen.
  ///
  /// In en, this message translates to:
  /// **'{camera} saw {what} in the last {within}'**
  String smartLinkingCondSeen(String camera, String what, String within);

  /// No description provided for @smartLinkingCondNotSeen.
  ///
  /// In en, this message translates to:
  /// **'{camera} saw no {what} in the last {within}'**
  String smartLinkingCondNotSeen(String camera, String what, String within);

  /// No description provided for @smartLinkingCondOther.
  ///
  /// In en, this message translates to:
  /// **'{camera}: other state'**
  String smartLinkingCondOther(String camera);

  /// No description provided for @smartLinkingNeedCondition.
  ///
  /// In en, this message translates to:
  /// **'Pick what the camera saw'**
  String get smartLinkingNeedCondition;

  /// No description provided for @smartLinkingTemplateWalksUp.
  ///
  /// In en, this message translates to:
  /// **'Someone walks up'**
  String get smartLinkingTemplateWalksUp;

  /// No description provided for @smartLinkingTemplateWalksUpHint.
  ///
  /// In en, this message translates to:
  /// **'Front then back camera'**
  String get smartLinkingTemplateWalksUpHint;

  /// No description provided for @smartLinkingTemplateCover.
  ///
  /// In en, this message translates to:
  /// **'Cover a camera'**
  String get smartLinkingTemplateCover;

  /// No description provided for @smartLinkingTemplateCoverHint.
  ///
  /// In en, this message translates to:
  /// **'Motion while a camera is offline'**
  String get smartLinkingTemplateCoverHint;

  /// No description provided for @smartLinkingTemplatePrivate.
  ///
  /// In en, this message translates to:
  /// **'Inside is private'**
  String get smartLinkingTemplatePrivate;

  /// No description provided for @smartLinkingTemplatePrivateHint.
  ///
  /// In en, this message translates to:
  /// **'People outside while inside is private'**
  String get smartLinkingTemplatePrivateHint;

  /// No description provided for @soundAlertsTitle.
  ///
  /// In en, this message translates to:
  /// **'Sound alerts'**
  String get soundAlertsTitle;

  /// No description provided for @soundAlertsHint.
  ///
  /// In en, this message translates to:
  /// **'Loud sounds and crying'**
  String get soundAlertsHint;

  /// No description provided for @soundAlertsLoud.
  ///
  /// In en, this message translates to:
  /// **'Loud sounds'**
  String get soundAlertsLoud;

  /// No description provided for @soundAlertsLoudHint.
  ///
  /// In en, this message translates to:
  /// **'Well above the room\'s usual quiet'**
  String get soundAlertsLoudHint;

  /// No description provided for @soundAlertsCry.
  ///
  /// In en, this message translates to:
  /// **'Crying'**
  String get soundAlertsCry;

  /// No description provided for @soundAlertsCryHint.
  ///
  /// In en, this message translates to:
  /// **'A baby, or anyone, crying'**
  String get soundAlertsCryHint;

  /// No description provided for @soundAlertsSensitivity.
  ///
  /// In en, this message translates to:
  /// **'Sensitivity'**
  String get soundAlertsSensitivity;

  /// No description provided for @soundAlertsSensitivityHint.
  ///
  /// In en, this message translates to:
  /// **'Higher hears softer sounds'**
  String get soundAlertsSensitivityHint;

  /// No description provided for @soundAlertsPrivate.
  ///
  /// In en, this message translates to:
  /// **'Heard by your hub, never kept'**
  String get soundAlertsPrivate;

  /// No description provided for @soundAlertsOnDemand.
  ///
  /// In en, this message translates to:
  /// **'Not for battery cameras'**
  String get soundAlertsOnDemand;

  /// No description provided for @soundAlertsNoVideo.
  ///
  /// In en, this message translates to:
  /// **'No video to listen to'**
  String get soundAlertsNoVideo;

  /// No description provided for @soundAlertsCrySlow.
  ///
  /// In en, this message translates to:
  /// **'This hub is too slow for crying'**
  String get soundAlertsCrySlow;

  /// No description provided for @soundAlertsCryNoModel.
  ///
  /// In en, this message translates to:
  /// **'This hub can\'t hear crying'**
  String get soundAlertsCryNoModel;

  /// No description provided for @soundAlertsCryFailed.
  ///
  /// In en, this message translates to:
  /// **'Crying detection didn\'t start'**
  String get soundAlertsCryFailed;

  /// No description provided for @soundAlertsUpdateHub.
  ///
  /// In en, this message translates to:
  /// **'Update your hub first'**
  String get soundAlertsUpdateHub;

  /// No description provided for @soundAlertsSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get soundAlertsSaved;

  /// No description provided for @soundAlertsActivityLoudOn.
  ///
  /// In en, this message translates to:
  /// **'Loud sound alerts on for {subject}'**
  String soundAlertsActivityLoudOn(String subject);

  /// No description provided for @soundAlertsActivityLoudOff.
  ///
  /// In en, this message translates to:
  /// **'Loud sound alerts off for {subject}'**
  String soundAlertsActivityLoudOff(String subject);

  /// No description provided for @soundAlertsActivityCryOn.
  ///
  /// In en, this message translates to:
  /// **'Crying alerts on for {subject}'**
  String soundAlertsActivityCryOn(String subject);

  /// No description provided for @soundAlertsActivityCryOff.
  ///
  /// In en, this message translates to:
  /// **'Crying alerts off for {subject}'**
  String soundAlertsActivityCryOff(String subject);

  /// No description provided for @soundsTitle.
  ///
  /// In en, this message translates to:
  /// **'Sounds'**
  String get soundsTitle;

  /// No description provided for @soundsHint.
  ///
  /// In en, this message translates to:
  /// **'Volumes, chimes and tunes'**
  String get soundsHint;

  /// No description provided for @soundsUnsupported.
  ///
  /// In en, this message translates to:
  /// **'No sound settings on this camera'**
  String get soundsUnsupported;

  /// No description provided for @soundsVolumes.
  ///
  /// In en, this message translates to:
  /// **'Volume'**
  String get soundsVolumes;

  /// No description provided for @soundsVolumeSpeaker.
  ///
  /// In en, this message translates to:
  /// **'Speaker'**
  String get soundsVolumeSpeaker;

  /// No description provided for @soundsVolumeTalk.
  ///
  /// In en, this message translates to:
  /// **'Talk'**
  String get soundsVolumeTalk;

  /// No description provided for @soundsVolumeDoorbell.
  ///
  /// In en, this message translates to:
  /// **'Doorbell'**
  String get soundsVolumeDoorbell;

  /// No description provided for @soundsVolumeAlarm.
  ///
  /// In en, this message translates to:
  /// **'Home Hub alarm'**
  String get soundsVolumeAlarm;

  /// No description provided for @soundsVolumeMessage.
  ///
  /// In en, this message translates to:
  /// **'Home Hub prompts'**
  String get soundsVolumeMessage;

  /// No description provided for @soundsDoorbellButton.
  ///
  /// In en, this message translates to:
  /// **'Button sound'**
  String get soundsDoorbellButton;

  /// No description provided for @soundsDoorbellButtonHint.
  ///
  /// In en, this message translates to:
  /// **'Plays when someone presses it'**
  String get soundsDoorbellButtonHint;

  /// No description provided for @soundsTunes.
  ///
  /// In en, this message translates to:
  /// **'Home Hub tunes'**
  String get soundsTunes;

  /// No description provided for @soundsEventAlarm.
  ///
  /// In en, this message translates to:
  /// **'Alarms'**
  String get soundsEventAlarm;

  /// No description provided for @soundsEventVisitor.
  ///
  /// In en, this message translates to:
  /// **'Doorbell presses'**
  String get soundsEventVisitor;

  /// No description provided for @soundsTuneAlarm.
  ///
  /// In en, this message translates to:
  /// **'Alarm'**
  String get soundsTuneAlarm;

  /// No description provided for @soundsTuneCitybird.
  ///
  /// In en, this message translates to:
  /// **'City bird'**
  String get soundsTuneCitybird;

  /// No description provided for @soundsTuneOriginaltune.
  ///
  /// In en, this message translates to:
  /// **'Original tune'**
  String get soundsTuneOriginaltune;

  /// No description provided for @soundsTunePianokey.
  ///
  /// In en, this message translates to:
  /// **'Piano key'**
  String get soundsTunePianokey;

  /// No description provided for @soundsTuneLoop.
  ///
  /// In en, this message translates to:
  /// **'Loop'**
  String get soundsTuneLoop;

  /// No description provided for @soundsTuneAttraction.
  ///
  /// In en, this message translates to:
  /// **'Attraction'**
  String get soundsTuneAttraction;

  /// No description provided for @soundsTuneHophop.
  ///
  /// In en, this message translates to:
  /// **'Hop hop'**
  String get soundsTuneHophop;

  /// No description provided for @soundsTuneGoodday.
  ///
  /// In en, this message translates to:
  /// **'Good day'**
  String get soundsTuneGoodday;

  /// No description provided for @soundsTuneOperetta.
  ///
  /// In en, this message translates to:
  /// **'Operetta'**
  String get soundsTuneOperetta;

  /// No description provided for @soundsTuneMoonlight.
  ///
  /// In en, this message translates to:
  /// **'Moonlight'**
  String get soundsTuneMoonlight;

  /// No description provided for @soundsTuneWaybackhome.
  ///
  /// In en, this message translates to:
  /// **'Way back home'**
  String get soundsTuneWaybackhome;

  /// No description provided for @soundsTuneOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get soundsTuneOff;

  /// No description provided for @soundsChimeVolume.
  ///
  /// In en, this message translates to:
  /// **'Volume'**
  String get soundsChimeVolume;

  /// No description provided for @soundsChimeLight.
  ///
  /// In en, this message translates to:
  /// **'Light'**
  String get soundsChimeLight;

  /// No description provided for @soundsChimeOffline.
  ///
  /// In en, this message translates to:
  /// **'Offline'**
  String get soundsChimeOffline;

  /// No description provided for @soundsChimeOfflineHint.
  ///
  /// In en, this message translates to:
  /// **'Changes when it\'s back online'**
  String get soundsChimeOfflineHint;

  /// No description provided for @soundsSilent.
  ///
  /// In en, this message translates to:
  /// **'Nothing plays while you change these'**
  String get soundsSilent;

  /// No description provided for @soundsSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get soundsSaved;

  /// No description provided for @soundsChanged.
  ///
  /// In en, this message translates to:
  /// **'Changed elsewhere. Showing the latest'**
  String get soundsChanged;

  /// Directly above the button it names. {terms} is termsLinkTerms, shown as a link.
  ///
  /// In en, this message translates to:
  /// **'By tapping {button}, you agree to the {terms}.'**
  String termsLine(String button, String terms);

  /// No description provided for @termsLinkTerms.
  ///
  /// In en, this message translates to:
  /// **'Terms of Service'**
  String get termsLinkTerms;

  /// {policy} is termsLinkPrivacy, shown as a link.
  ///
  /// In en, this message translates to:
  /// **'How we use your data: {policy}.'**
  String termsPrivacyLine(String policy);

  /// No description provided for @termsLinkPrivacy.
  ///
  /// In en, this message translates to:
  /// **'Privacy Policy'**
  String get termsLinkPrivacy;

  /// No description provided for @termsAgree.
  ///
  /// In en, this message translates to:
  /// **'Agree'**
  String get termsAgree;

  /// No description provided for @termsNotNow.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get termsNotNow;

  /// No description provided for @termsFirstTitle.
  ///
  /// In en, this message translates to:
  /// **'Before you start'**
  String get termsFirstTitle;

  /// No description provided for @termsUpdatedTitle.
  ///
  /// In en, this message translates to:
  /// **'We\'ve updated our terms'**
  String get termsUpdatedTitle;

  /// Settings → Hub row and page: the hub keeps cameras' time zone and clock (ADR 0043)
  ///
  /// In en, this message translates to:
  /// **'Camera time'**
  String get timeP2pHubTitle;

  /// No description provided for @timeP2pSync.
  ///
  /// In en, this message translates to:
  /// **'Cameras follow the hub'**
  String get timeP2pSync;

  /// Phone only: cameras take this phone's time zone and clock
  ///
  /// In en, this message translates to:
  /// **'Cameras follow this phone'**
  String get timeP2pSyncPhone;

  /// No description provided for @timeP2pSyncHint.
  ///
  /// In en, this message translates to:
  /// **'Time zone, summer time and clock'**
  String get timeP2pSyncHint;

  /// No description provided for @timeP2pZone.
  ///
  /// In en, this message translates to:
  /// **'Hub time zone'**
  String get timeP2pZone;

  /// No description provided for @timeP2pZoneUnset.
  ///
  /// In en, this message translates to:
  /// **'Not set'**
  String get timeP2pZoneUnset;

  /// No description provided for @timeP2pZoneUnsetHint.
  ///
  /// In en, this message translates to:
  /// **'Needed for cameras\' zones'**
  String get timeP2pZoneUnsetHint;

  /// No description provided for @timeP2pCameras.
  ///
  /// In en, this message translates to:
  /// **'Cameras'**
  String get timeP2pCameras;

  /// No description provided for @timeP2pFootnote.
  ///
  /// In en, this message translates to:
  /// **'Checked when a camera comes online and daily'**
  String get timeP2pFootnote;

  /// No description provided for @timeP2pOffFootnote.
  ///
  /// In en, this message translates to:
  /// **'Cameras keep the time they have'**
  String get timeP2pOffFootnote;

  /// No description provided for @timeP2pSaved.
  ///
  /// In en, this message translates to:
  /// **'Camera time saved'**
  String get timeP2pSaved;

  /// No description provided for @timeP2pInStep.
  ///
  /// In en, this message translates to:
  /// **'On time'**
  String get timeP2pInStep;

  /// No description provided for @timeP2pNearest.
  ///
  /// In en, this message translates to:
  /// **'Nearest offset'**
  String get timeP2pNearest;

  /// No description provided for @timeP2pPending.
  ///
  /// In en, this message translates to:
  /// **'Not checked yet'**
  String get timeP2pPending;

  /// No description provided for @timeP2pNoZone.
  ///
  /// In en, this message translates to:
  /// **'Clock only'**
  String get timeP2pNoZone;

  /// No description provided for @timeP2pFailed.
  ///
  /// In en, this message translates to:
  /// **'Not checked'**
  String get timeP2pFailed;

  /// No description provided for @timeP2pUnsupported.
  ///
  /// In en, this message translates to:
  /// **'Can\'t set here'**
  String get timeP2pUnsupported;

  /// No description provided for @timeP2pReasonNoDst.
  ///
  /// In en, this message translates to:
  /// **'No summer time setting'**
  String get timeP2pReasonNoDst;

  /// No description provided for @timeP2pReasonDstStep.
  ///
  /// In en, this message translates to:
  /// **'Odd summer time step'**
  String get timeP2pReasonDstStep;

  /// No description provided for @timeP2pReasonOffsetRange.
  ///
  /// In en, this message translates to:
  /// **'Zone out of its range'**
  String get timeP2pReasonOffsetRange;

  /// No description provided for @timeP2pReasonIrregular.
  ///
  /// In en, this message translates to:
  /// **'Irregular this year'**
  String get timeP2pReasonIrregular;

  /// No description provided for @timeP2pErrorOffline.
  ///
  /// In en, this message translates to:
  /// **'No answer, retrying'**
  String get timeP2pErrorOffline;

  /// No description provided for @timeP2pErrorBusy.
  ///
  /// In en, this message translates to:
  /// **'Busy, retrying'**
  String get timeP2pErrorBusy;

  /// No description provided for @timeP2pErrorOther.
  ///
  /// In en, this message translates to:
  /// **'Refused, retrying'**
  String get timeP2pErrorOther;

  /// No description provided for @timeP2pFollows.
  ///
  /// In en, this message translates to:
  /// **'Follows your hub\'s time zone'**
  String get timeP2pFollows;

  /// Camera time page, Phone only
  ///
  /// In en, this message translates to:
  /// **'Follows this phone\'s time zone'**
  String get timeP2pFollowsPhone;

  /// No description provided for @timeP2pFollowsNearest.
  ///
  /// In en, this message translates to:
  /// **'Nearest offset, no summer time'**
  String get timeP2pFollowsNearest;

  /// No description provided for @timeP2pFollowsHub.
  ///
  /// In en, this message translates to:
  /// **'It follows the hub. Change it in Camera time'**
  String get timeP2pFollowsHub;

  /// Error, Phone only: the camera's zone is set from this phone
  ///
  /// In en, this message translates to:
  /// **'It follows this phone\'s time zone'**
  String get timeP2pFollowsHubPhone;

  /// Network page switch: Reolink's own UID/P2P cloud connection (ADR 0043)
  ///
  /// In en, this message translates to:
  /// **'Reolink cloud connection'**
  String get timeP2pCloud;

  /// No description provided for @timeP2pCloudHint.
  ///
  /// In en, this message translates to:
  /// **'Off: Reolink\'s app at home only'**
  String get timeP2pCloudHint;

  /// No description provided for @timeP2pCloudFootnote.
  ///
  /// In en, this message translates to:
  /// **'Off is safer'**
  String get timeP2pCloudFootnote;

  /// No description provided for @timeP2pCloudOnTitle.
  ///
  /// In en, this message translates to:
  /// **'Turn on Reolink cloud?'**
  String get timeP2pCloudOnTitle;

  /// No description provided for @timeP2pCloudOnHelper.
  ///
  /// In en, this message translates to:
  /// **'Reolink\'s servers can then reach this camera'**
  String get timeP2pCloudOnHelper;

  /// No description provided for @timeP2pCloudOnAction.
  ///
  /// In en, this message translates to:
  /// **'Turn on'**
  String get timeP2pCloudOnAction;

  /// No description provided for @timeP2pSecureCloud.
  ///
  /// In en, this message translates to:
  /// **'Turn off Reolink cloud'**
  String get timeP2pSecureCloud;

  /// No description provided for @timeP2pSecureCloudHint.
  ///
  /// In en, this message translates to:
  /// **'Reolink\'s app then works only at home'**
  String get timeP2pSecureCloudHint;

  /// No description provided for @timeP2pSecureCloudDone.
  ///
  /// In en, this message translates to:
  /// **'Reolink cloud off'**
  String get timeP2pSecureCloudDone;

  /// No description provided for @timeP2pActivityOn.
  ///
  /// In en, this message translates to:
  /// **'Cameras follow the hub\'s time'**
  String get timeP2pActivityOn;

  /// Activity, Phone only
  ///
  /// In en, this message translates to:
  /// **'Cameras follow this phone\'s time'**
  String get timeP2pActivityOnPhone;

  /// No description provided for @timeP2pActivityOff.
  ///
  /// In en, this message translates to:
  /// **'Cameras keep their own time'**
  String get timeP2pActivityOff;

  /// No description provided for @timeP2pActivityZone.
  ///
  /// In en, this message translates to:
  /// **'Hub time zone: {zone}'**
  String timeP2pActivityZone(String zone);

  /// Activity, Phone only: the zone cameras follow
  ///
  /// In en, this message translates to:
  /// **'Time zone: {zone}'**
  String timeP2pActivityZonePhone(String zone);

  /// No description provided for @timelapseTitle.
  ///
  /// In en, this message translates to:
  /// **'Time lapse'**
  String get timelapseTitle;

  /// No description provided for @timelapseSettingsHint.
  ///
  /// In en, this message translates to:
  /// **'Hours in a few seconds'**
  String get timelapseSettingsHint;

  /// No description provided for @timelapseUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Not on battery cameras'**
  String get timelapseUnavailable;

  /// No description provided for @timelapseClip.
  ///
  /// In en, this message translates to:
  /// **'Time lapse'**
  String get timelapseClip;

  /// No description provided for @timelapseRunning.
  ///
  /// In en, this message translates to:
  /// **'Taking a time lapse'**
  String get timelapseRunning;

  /// No description provided for @timelapseIdle.
  ///
  /// In en, this message translates to:
  /// **'Not running'**
  String get timelapseIdle;

  /// No description provided for @timelapseWaiting.
  ///
  /// In en, this message translates to:
  /// **'Waiting for video'**
  String get timelapseWaiting;

  /// No description provided for @timelapseFrames.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 frame} other{{count} frames}}'**
  String timelapseFrames(int count);

  /// No description provided for @timelapseEnds.
  ///
  /// In en, this message translates to:
  /// **'Ends {time}'**
  String timelapseEnds(String time);

  /// No description provided for @timelapseNext.
  ///
  /// In en, this message translates to:
  /// **'Next at {time}'**
  String timelapseNext(String time);

  /// No description provided for @timelapseSummary.
  ///
  /// In en, this message translates to:
  /// **'{frames} · plays {length}'**
  String timelapseSummary(String frames, String length);

  /// No description provided for @timelapseStart.
  ///
  /// In en, this message translates to:
  /// **'Start'**
  String get timelapseStart;

  /// No description provided for @timelapseStop.
  ///
  /// In en, this message translates to:
  /// **'Stop'**
  String get timelapseStop;

  /// No description provided for @timelapseEvery.
  ///
  /// In en, this message translates to:
  /// **'One frame every'**
  String get timelapseEvery;

  /// No description provided for @timelapseFor.
  ///
  /// In en, this message translates to:
  /// **'For'**
  String get timelapseFor;

  /// No description provided for @timelapsePlayback.
  ///
  /// In en, this message translates to:
  /// **'Plays at'**
  String get timelapsePlayback;

  /// No description provided for @timelapseVideo.
  ///
  /// In en, this message translates to:
  /// **'Video'**
  String get timelapseVideo;

  /// No description provided for @timelapseDaily.
  ///
  /// In en, this message translates to:
  /// **'Every day'**
  String get timelapseDaily;

  /// No description provided for @timelapseDailyHint.
  ///
  /// In en, this message translates to:
  /// **'Starts on its own'**
  String get timelapseDailyHint;

  /// No description provided for @timelapseStartsAt.
  ///
  /// In en, this message translates to:
  /// **'Starts at'**
  String get timelapseStartsAt;

  /// No description provided for @timelapseSingleStream.
  ///
  /// In en, this message translates to:
  /// **'Pauses while someone watches HD'**
  String get timelapseSingleStream;

  /// No description provided for @timelapsePhoneNote.
  ///
  /// In en, this message translates to:
  /// **'Runs only while Camstead is open'**
  String get timelapsePhoneNote;

  /// No description provided for @timelapseSeconds.
  ///
  /// In en, this message translates to:
  /// **'{count} s'**
  String timelapseSeconds(int count);

  /// No description provided for @timelapseMinutes.
  ///
  /// In en, this message translates to:
  /// **'{count} min'**
  String timelapseMinutes(int count);

  /// No description provided for @timelapseHours.
  ///
  /// In en, this message translates to:
  /// **'{count} h'**
  String timelapseHours(int count);

  /// No description provided for @timelapseDays.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 day} other{{count} days}}'**
  String timelapseDays(int count);

  /// No description provided for @timelapseFps.
  ///
  /// In en, this message translates to:
  /// **'{count} fps'**
  String timelapseFps(int count);

  /// No description provided for @timelineHub.
  ///
  /// In en, this message translates to:
  /// **'Hub'**
  String get timelineHub;

  /// No description provided for @timelinePhone.
  ///
  /// In en, this message translates to:
  /// **'This phone'**
  String get timelinePhone;

  /// No description provided for @timelineCard.
  ///
  /// In en, this message translates to:
  /// **'Card'**
  String get timelineCard;

  /// No description provided for @timelineCloud.
  ///
  /// In en, this message translates to:
  /// **'Cloud'**
  String get timelineCloud;

  /// No description provided for @timelineEvents.
  ///
  /// In en, this message translates to:
  /// **'Events'**
  String get timelineEvents;

  /// No description provided for @timelineGap.
  ///
  /// In en, this message translates to:
  /// **'No video'**
  String get timelineGap;

  /// No description provided for @timelineManual.
  ///
  /// In en, this message translates to:
  /// **'Recording'**
  String get timelineManual;

  /// No description provided for @timelineEventClip.
  ///
  /// In en, this message translates to:
  /// **'Event clip'**
  String get timelineEventClip;

  /// No description provided for @timelinePlayer.
  ///
  /// In en, this message translates to:
  /// **'Video'**
  String get timelinePlayer;

  /// No description provided for @timelineTapToPlay.
  ///
  /// In en, this message translates to:
  /// **'Tap the day to play'**
  String get timelineTapToPlay;

  /// No description provided for @timelineReadingCard.
  ///
  /// In en, this message translates to:
  /// **'Reading the card…'**
  String get timelineReadingCard;

  /// No description provided for @timelineCardUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Card not reachable now'**
  String get timelineCardUnavailable;

  /// No description provided for @timelineCloudUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Cloud not reachable now'**
  String get timelineCloudUnavailable;

  /// No description provided for @timelineNothing.
  ///
  /// In en, this message translates to:
  /// **'Nothing recorded this day'**
  String get timelineNothing;

  /// No description provided for @timelineNothingHelper.
  ///
  /// In en, this message translates to:
  /// **'Record 24/7 in camera settings'**
  String get timelineNothingHelper;

  /// No description provided for @timelineNow.
  ///
  /// In en, this message translates to:
  /// **'now'**
  String get timelineNow;

  /// No description provided for @timelineNoCameras.
  ///
  /// In en, this message translates to:
  /// **'No cameras yet'**
  String get timelineNoCameras;

  /// Recording timeline button: one row per source (hub, card, cloud) instead of the combined row
  ///
  /// In en, this message translates to:
  /// **'By source'**
  String get timelineBySource;

  /// Recording timeline button: back to one combined row
  ///
  /// In en, this message translates to:
  /// **'One track'**
  String get timelineOneTrack;

  /// ADR 0067, Add camera → Tuya → Cameras through Tuya's cloud: the headline of the form for the owner's own Tuya cloud project (made on Tuya's IoT Development Platform)
  ///
  /// In en, this message translates to:
  /// **'Your Tuya project'**
  String get tuyaSignInTitle;

  /// One line under tuyaSignInTitle: the owner's Smart Life (or Tuya Smart) app account must be linked to the project on Tuya's platform (its QR code, scanned in the app) for its cameras to show
  ///
  /// In en, this message translates to:
  /// **'Link Smart Life to it in Tuya\'s console'**
  String get tuyaLinkLine;

  /// Under the Tuya form's title: some Tuya cameras can be added on the home network instead (the brand's other line, Cameras with ONVIF), without Tuya's cloud
  ///
  /// In en, this message translates to:
  /// **'Works on your Wi-Fi without the app\'s cloud'**
  String get tuyaOnvifNote;

  /// The field for the Tuya cloud project's Access ID (Client ID), as Tuya's platform names it on the project's overview. Keep Tuya's own term
  ///
  /// In en, this message translates to:
  /// **'Access ID'**
  String get tuyaAccessId;

  /// The field for the Tuya cloud project's Access Secret (Client Secret), as Tuya's platform names it. Also the field of the sheet that signs a Tuya camera in again after the secret was reset
  ///
  /// In en, this message translates to:
  /// **'Access Secret'**
  String get tuyaAccessSecret;

  /// Helper under the Access Secret field: the hub keeps the secret (sealed) because every request to Tuya is signed with it; the secret itself is never sent
  ///
  /// In en, this message translates to:
  /// **'Kept on your hub to sign requests to Tuya'**
  String get tuyaSecretKept;

  /// tuyaSecretKept in Phone only, where the hub is this phone
  ///
  /// In en, this message translates to:
  /// **'Kept on this phone to sign requests to Tuya'**
  String get tuyaSecretKeptPhone;

  /// Button under the Tuya form: the hub checks the project and lists the linked account's cameras
  ///
  /// In en, this message translates to:
  /// **'Connect'**
  String get tuyaConnect;

  /// The Access ID field is empty
  ///
  /// In en, this message translates to:
  /// **'Enter the Access ID'**
  String get tuyaAccessIdMissing;

  /// The Access Secret field is empty
  ///
  /// In en, this message translates to:
  /// **'Enter the Access Secret'**
  String get tuyaSecretMissing;

  /// Tuya refused the project's Access ID or Access Secret (hub error camera_auth_failed for a Tuya camera)
  ///
  /// In en, this message translates to:
  /// **'Access ID or Secret is wrong'**
  String get tuyaRefused;

  /// The project has no cameras: no Smart Life account is linked to it, or the linked one has no cameras (hub error not_in_account)
  ///
  /// In en, this message translates to:
  /// **'No cameras linked to this project'**
  String get tuyaNoCameras;

  /// ADR 0067: the one line under the first-view sheet's line for a Tuya camera: live video uses the IoT Video Live Stream service of the owner's own Tuya project (its trial or plan)
  ///
  /// In en, this message translates to:
  /// **'Uses your Tuya project\'s video service'**
  String get tuyaCloudVideoNote;

  /// ADR 0073, Add camera → Verkada: the headline of the form for the owner's Verkada organization (its id and an API key made in Verkada Command)
  ///
  /// In en, this message translates to:
  /// **'Your Verkada organization'**
  String get verkadaSignInTitle;

  /// One line under verkadaSignInTitle: only an organization admin can make an API key, in Verkada Command (Admin, API & Integrations)
  ///
  /// In en, this message translates to:
  /// **'An org admin makes the key in Command'**
  String get verkadaKeyLine;

  /// Under the Verkada form's title: the permissions the API key needs (Cameras read-only, and Streaming live) for the hub to list the cameras and play live video
  ///
  /// In en, this message translates to:
  /// **'Give it Cameras and Streaming access'**
  String get verkadaPermissionsNote;

  /// The field for the Verkada organization's id, as Command names it at the top of its API Keys page. Keep Verkada's own term
  ///
  /// In en, this message translates to:
  /// **'Organization ID'**
  String get verkadaOrgId;

  /// Helper under the Organization ID field: where Verkada Command shows it
  ///
  /// In en, this message translates to:
  /// **'At the top of Command\'s API Keys page'**
  String get verkadaOrgIdHelper;

  /// The field for the Verkada API key. Also the field of the sheet that signs a Verkada camera in again after the key was deleted or expired
  ///
  /// In en, this message translates to:
  /// **'API key'**
  String get verkadaApiKey;

  /// Helper under the API key field: the hub keeps the key (sealed) to get Verkada's short-lived tokens; it goes only to Verkada's API
  ///
  /// In en, this message translates to:
  /// **'Kept on your hub, sent only to Verkada'**
  String get verkadaKeyKept;

  /// verkadaKeyKept in Phone only, where the hub is this phone
  ///
  /// In en, this message translates to:
  /// **'Kept on this phone, sent only to Verkada'**
  String get verkadaKeyKeptPhone;

  /// Button under the Verkada form: the hub checks the key and lists the organization's cameras
  ///
  /// In en, this message translates to:
  /// **'Connect'**
  String get verkadaConnect;

  /// The Organization ID field is empty
  ///
  /// In en, this message translates to:
  /// **'Enter the Organization ID'**
  String get verkadaOrgIdMissing;

  /// The API key field is empty
  ///
  /// In en, this message translates to:
  /// **'Enter the API key'**
  String get verkadaKeyMissing;

  /// Verkada refused the API key: wrong, expired, deleted or of another organization (hub error camera_auth_failed for a Verkada camera)
  ///
  /// In en, this message translates to:
  /// **'Verkada refused this key'**
  String get verkadaRefused;

  /// The key works but reaches no camera: none in the organization, or the key is scoped to sites without cameras (hub error not_in_account)
  ///
  /// In en, this message translates to:
  /// **'This key reaches no cameras'**
  String get verkadaNoCameras;

  /// ADR 0073: the one line under the first-view sheet's line for a Verkada camera: live video comes through Verkada's Streaming API, which the API key must be allowed
  ///
  /// In en, this message translates to:
  /// **'Needs the key\'s Streaming access'**
  String get verkadaCloudVideoNote;

  /// ADR 0072, Add camera → Vivint → Sign in to Vivint: the one line under the title. The sign-in only fetches each camera's address and login on the home network from Vivint's cloud; the video and sound come from the camera or the panel on the LAN, never through Vivint's servers
  ///
  /// In en, this message translates to:
  /// **'Video stays on your home network'**
  String get vivintVideoLocal;

  /// ADR 0072: the line on the code step when Vivint asks for an authenticator app's code (TOTP) and names no phone or email it sent one to
  ///
  /// In en, this message translates to:
  /// **'Enter the code from your authenticator app'**
  String get vivintCodeApp;

  /// ADR 0072: the account signed in but has no cameras or doorbells (hub error not_in_account for a Vivint sign-in)
  ///
  /// In en, this message translates to:
  /// **'No cameras in this Vivint account'**
  String get vivintNoCameras;

  /// ADR 0070, Add camera → Wyze: the field for the developer API key's id, made on Wyze's developer console. A label
  ///
  /// In en, this message translates to:
  /// **'Key ID'**
  String get wyzeKeyId;

  /// Under wyzeKeyId: where the owner makes the key (Wyze's own developer console). One line
  ///
  /// In en, this message translates to:
  /// **'From developer-api-console.wyze.com'**
  String get wyzeKeyIdHelper;

  /// ADR 0070: the field for the developer API key itself. A label
  ///
  /// In en, this message translates to:
  /// **'API key'**
  String get wyzeApiKey;

  /// Under wyzeApiKey: the hub sends the key to Wyze's sign-in and keeps only Wyze's refresh token. One line
  ///
  /// In en, this message translates to:
  /// **'Sent only to Wyze, never kept'**
  String get wyzeApiKeyHelper;

  /// Error under the key fields when one is empty. One line
  ///
  /// In en, this message translates to:
  /// **'Add the key ID and API key'**
  String get wyzeKeyMissing;

  /// The note under Wyze's sign-in title: a Cam v3 or Pan v3 with Wyze's RTSP firmware can use the line Cameras with RTSP firmware instead, with no cloud. One line
  ///
  /// In en, this message translates to:
  /// **'Works on your Wi-Fi without the app\'s cloud'**
  String get wyzeRtspNote;

  /// The code step for Wyze when the account uses an authenticator app (nothing is sent). One line
  ///
  /// In en, this message translates to:
  /// **'Use the code in your authenticator app'**
  String get wyzeCodeFromApp;

  /// ADR 0070: one more line in the first live view's question (Video through Wyze): Wyze limits live view outside its app by plan (Cam Plus); unverified for the hub. One line
  ///
  /// In en, this message translates to:
  /// **'Wyze\'s plans may limit this'**
  String get wyzePlanNote;

  /// Add camera → Milestone → XProtect's cameras (ADR 0098): the user field's label, a basic user of the XProtect system or a Windows user
  ///
  /// In en, this message translates to:
  /// **'XProtect user'**
  String get xprotectUser;

  /// Under the XProtect user field: a Windows (Active Directory or the server's own) user is typed with its domain and a backslash; a basic user's name is typed as it is
  ///
  /// In en, this message translates to:
  /// **'A Windows user as DOMAIN\\name'**
  String get xprotectUserHelper;
}

class _AppLocalizationsDelegate
    extends LocalizationsDelegate<AppLocalizations> {
  const _AppLocalizationsDelegate();

  @override
  Future<AppLocalizations> load(Locale locale) {
    return SynchronousFuture<AppLocalizations>(lookupAppLocalizations(locale));
  }

  @override
  bool isSupported(Locale locale) =>
      <String>['en'].contains(locale.languageCode);

  @override
  bool shouldReload(_AppLocalizationsDelegate old) => false;
}

AppLocalizations lookupAppLocalizations(Locale locale) {
  // Lookup logic when only language code is specified.
  switch (locale.languageCode) {
    case 'en':
      return AppLocalizationsEn();
  }

  throw FlutterError(
    'AppLocalizations.delegate failed to load unsupported locale "$locale". This is likely '
    'an issue with the localizations generation tool. Please file an issue '
    'on GitHub with a reproducible sample app and the gen-l10n configuration '
    'that was used.',
  );
}
