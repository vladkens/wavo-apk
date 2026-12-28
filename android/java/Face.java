// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
package me.vladkens.wavo;

import android.content.Context;
import android.graphics.Canvas;
import android.view.View;

/** What the button looks like, drawn in src/face.rs. */
public final class Face extends View {
  public Face(Context context) {
    super(context);
  }

  @Override protected native void onDraw(Canvas canvas);
}
