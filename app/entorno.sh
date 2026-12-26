# Variables para compilar a Android desde Git Bash:  source entorno.sh
_sdk="$(cygpath -m "$LOCALAPPDATA")/Android/Sdk"
export ANDROID_HOME="$_sdk"
export ANDROID_NDK_ROOT="$(ls -d "$_sdk"/ndk/* | sort -V | tail -1)"
export ANDROID_NDK_HOME="$ANDROID_NDK_ROOT" ANDROID_NDK="$ANDROID_NDK_ROOT"
_bin="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/windows-x86_64/bin"
for _t in aarch64-linux-android x86_64-linux-android; do
  _u="${_t//-/_}"; _U="${_u^^}"
  export "CC_$_u=$_bin/clang.exe" "CXX_$_u=$_bin/clang++.exe" "AR_$_u=$_bin/llvm-ar.exe"
  export "CFLAGS_$_u=--target=${_t}26" "CXXFLAGS_$_u=--target=${_t}26"
  export "CARGO_TARGET_${_U}_LINKER=$_bin/clang.exe"
  export "CARGO_TARGET_${_U}_RUSTFLAGS=-Clink-arg=--target=${_t}26 -Clink-arg=-Wl,-z,max-page-size=16384"
done
export JAVA_HOME="C:/Program Files/Android/Android Studio/jbr"
export ANDROID_PLATFORM="$(basename "$(ls -d "$_sdk"/platforms/* | sort -V | tail -1)")"
