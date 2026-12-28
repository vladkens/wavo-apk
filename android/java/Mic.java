// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
package me.vladkens.wavo;

import android.accessibilityservice.AccessibilityService;
import android.view.View;
import android.view.accessibility.AccessibilityEvent;

/** Android starts a service only by its Java class; every method is in src/button.rs. */
public final class Mic extends AccessibilityService implements View.OnClickListener, Runnable {
  static {
    System.loadLibrary("wavo_apk");
  }

  @Override protected native void onServiceConnected();
  @Override public native void onAccessibilityEvent(AccessibilityEvent event);
  @Override public native void onInterrupt();
  @Override public native void onDestroy();
  @Override public native void onClick(View view);
  @Override public native void run();
}
