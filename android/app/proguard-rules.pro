# JNA finds these by their names. https://github.com/java-native-access/jna/blob/master/www/FrequentlyAskedQuestions.md
-dontwarn java.awt.*
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class app.folio.core.** { *; }
# https://developer.android.com/identity/credential-manager/prerequisites
-if class androidx.credentials.CredentialManager
-keep class androidx.credentials.playservices.** { *; }
