# The one of the NDK, told by the environment what it only takes as variables (Cargo's `cmake` passes none of Android's).
# Named like it: that is how that crate knows not to add options of its own.
set(ANDROID_ABI "$ENV{FOLIO_ANDROID_ABI}")
set(ANDROID_PLATFORM android-28)
set(ANDROID_STL c++_shared)
include("$ENV{ANDROID_NDK_ROOT}/build/cmake/android.toolchain.cmake")
