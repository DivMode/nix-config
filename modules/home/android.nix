{ pkgs, ... }:
let
  shell = import ../../lib/shell.nix { inherit pkgs; };

  # A JDK and Android SDK so a project's Gradle build (Kotlin compile, unit
  # tests) runs on this Mac instead of only in CI. The versions follow the
  # Android project this was added for, not a general preference: its Gradle
  # build compiles against compileSdk 36 with a Java 25 toolchain, and its CI
  # container installs Temurin 25.0.3, the build packaged here.
  jdk = pkgs.temurin-bin-25;

  # nixpkgs packages the SDK components itself; a composition is the whole
  # SDK directory Gradle reads through ANDROID_HOME. It is in the store and
  # therefore read-only, so it must already contain every component the build
  # asks for: the Android Gradle Plugin cannot download a missing build-tools
  # or platform into it, and fails naming the one it wanted. Add that version
  # here when a project moves.
  #
  # Only what a Gradle compile needs: no emulator, system images, NDK, or
  # CMake. platform-tools (adb) is part of every composition, but nothing here
  # puts the SDK on PATH, so it does not become the machine's `adb`.
  #
  # The SDK license acceptance and the unfree allowance these components need
  # are nixpkgs settings, so they are declared with the system's nixpkgs in
  # ../darwin/nix.nix (Home Manager uses the global pkgs and cannot set them).
  androidSdk =
    (pkgs.androidenv.composeAndroidPackages {
      platformVersions = [ "36" ];
      buildToolsVersions = [ "36.0.0" ];
      includeEmulator = false;
      includeSystemImages = false;
      includeNDK = false;
      includeCmake = false;
      # The legacy "tools" package (26.1.1) is included by default and ships
      # an x86_64 emulator plus a JDK 8 dependency; nothing in a Gradle build
      # uses it (cmdline-tools replaces it).
      toolsVersion = null;
    }).androidsdk;
  androidHome = "${androidSdk}/libexec/android-sdk";

  # A VNC viewer that takes the password from VNC_PASSWORD, so a script can open
  # it without a prompt; macOS's own Screen Sharing cannot. The package's command
  # hands the app to `open` and returns at once, which would let that script close
  # its tunnel under the window. This one runs until the window closes.
  vncviewer = shell.writeShellScriptBin "vncviewer" ''
    exec ${pkgs.tigervnc}/Applications/TigerVNC.app/Contents/MacOS/vncviewer "$@"
  '';
in
{
  home.packages = [
    jdk
    # Shows and controls a phone's screen over adb. The caller picks the adb
    # through ADB=; the wrapper's own copy never reaches PATH.
    pkgs.scrcpy
    # The same for a phone whose adb is down.
    vncviewer
  ];

  home.sessionVariables = {
    JAVA_HOME = jdk.home;
    ANDROID_HOME = androidHome;
    # Deprecated by Google in favour of ANDROID_HOME, but older tools read
    # only this one; both name the same directory.
    ANDROID_SDK_ROOT = androidHome;
  };
}
