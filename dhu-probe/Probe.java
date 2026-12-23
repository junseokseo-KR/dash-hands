package dev.dashhands.dhutest;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.GestureDescription;
import android.graphics.Path;
import android.view.accessibility.AccessibilityEvent;

public final class Probe extends AccessibilityService {
    static Probe active;
    @Override protected void onServiceConnected() { active = this; }
    @Override public void onDestroy() {
        if (active == this) active = null;
        super.onDestroy();
    }
    @Override public void onAccessibilityEvent(AccessibilityEvent event) {}
    @Override public void onInterrupt() {}

    boolean tap(int id, int x, int y, GestureResultCallback callback) {
        if (id <= 0) return false;
        Path path = new Path();
        path.moveTo(x, y);
        GestureDescription gesture = new GestureDescription.Builder().setDisplayId(id)
            .addStroke(new GestureDescription.StrokeDescription(path, 0, 80)).build();
        return dispatchGesture(gesture, callback, null);
    }
}

