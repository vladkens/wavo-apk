// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
package me.vladkens.wavo;

import android.app.Activity;
import android.content.DialogInterface;
import android.os.Bundle;
import android.view.View;

/** The app's screen, filled in by src/setup.rs. */
public final class Setup extends Activity
    implements View.OnClickListener, DialogInterface.OnClickListener, Runnable {
  static {
    System.loadLibrary("wavo_apk");
  }

  @Override protected void onCreate(Bundle state) {
    super.onCreate(state);
    setContentView(R.layout.setup);
    fill();
  }

  @Override protected void onResume() {
    super.onResume();
    run();
  }

  @Override public void onClick(DialogInterface dialog, int at) {
    dialog.dismiss();
    pick(at);
  }

  private native void fill();
  private native void pick(int at);
  @Override public native void onClick(View view);
  @Override public native void run();
}
