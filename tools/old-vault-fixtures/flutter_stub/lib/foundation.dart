// Stand-in for package:flutter/foundation.dart so the old app's pure-Dart
// vault code (which only needs these from Flutter, via app_logger) runs on the Dart VM.
const bool kDebugMode = false;
const bool kReleaseMode = true;
const bool kProfileMode = false;
const bool kIsWeb = false;
void debugPrint(String? message, {int? wrapWidth}) => print(message);
