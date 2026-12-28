package org.gamelauncher.mustyou;

import android.app.Activity;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.os.Bundle;
import android.view.HapticFeedbackConstants;
import android.view.View;
import android.view.WindowManager;
import org.rustui.gallery.RustUiActivity;

/** One native engine lifetime in the app's private :krkr process. */
public final class KrkrSessionActivity extends RustUiActivity {
    private static final String GAME = "org.gamelauncher.mustyou.game";
    private static final String LANDSCAPE = "org.gamelauncher.mustyou.landscape";

    public static void launch(Activity launcher, String entry, boolean landscape) {
        Intent intent = new Intent(launcher, KrkrSessionActivity.class);
        intent.putExtra(GAME, entry);
        intent.putExtra(LANDSCAPE, landscape);
        launcher.startActivity(intent);
    }

    public static String session(Activity activity) {
        // Only the non-exported component accepts a serialized game entry.
        if (!(activity instanceof KrkrSessionActivity)) return null;
        return activity.getIntent().getStringExtra(GAME);
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        if (getIntent().getBooleanExtra(LANDSCAPE, false)) {
            setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE);
        }
    }

    @Override public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) {
            getWindow().getDecorView().setSystemUiVisibility(
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                | View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_STABLE);
        }
    }

    public void controlHaptic() {
        runOnUiThread(() -> getWindow().getDecorView()
            .performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY));
    }

    @Override protected void onDestroy() {
        super.onDestroy();
        // engine_destroy does not reset the TJS singleton. End only this
        // dedicated runtime after NativeActivity has shut down its Rust thread.
        if (isFinishing()) System.exit(0);
    }
}
