// SPDX-License-Identifier: AGPL-3.0-or-later

package io.github.rustytavern;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.PowerManager;
import android.provider.Settings;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/** The app's one screen. Opening the app starts the server. */
public final class MainActivity extends Activity {
    private TextView state;
    private Button open;
    private Button toggle;
    private TextView batteryWhy;
    private Button battery;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        LinearLayout page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setGravity(Gravity.CENTER);

        TextView title = text(page, 28);
        title.setText(R.string.app_name);
        state = text(page, 16);
        open = button(page, R.string.open, v -> openBrowser());
        toggle = button(page, R.string.start, v -> toggle());
        batteryWhy = text(page, 14);
        batteryWhy.setText(R.string.battery_why);
        battery = button(page, R.string.battery, v -> askBattery());

        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.addView(page);
        // From Android 15 on, apps draw behind the system bars.
        int edge = dp(24);
        scroll.setOnApplyWindowInsetsListener((v, insets) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                Insets bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                page.setPadding(edge + bars.left, edge + bars.top, edge + bars.right, edge + bars.bottom);
            } else {
                page.setPadding(edge, edge, edge, edge);
            }
            return insets;
        });
        setContentView(scroll);

        // Not when Android rebuilds the screen: the user may have stopped it.
        if (saved == null) {
            ServerService.start(this);
            if (Build.VERSION.SDK_INT >= 33
                    && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 0);
            }
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        ServerService.listen(this::show);
        show();
    }

    @Override
    protected void onPause() {
        ServerService.listen(null);
        super.onPause();
    }

    private void show() {
        ServerService.Status s = ServerService.status();
        String error = ServerService.error();
        boolean stopped = s == ServerService.Status.STOPPED;
        boolean running = s == ServerService.Status.IDLE || s == ServerService.Status.BUSY;
        state.setText(stopped && error != null ? error : ServerService.describe(this));
        open.setEnabled(running);
        toggle.setText(stopped ? R.string.start : R.string.stop);
        toggle.setEnabled(stopped || running);
        boolean allowed = getSystemService(PowerManager.class).isIgnoringBatteryOptimizations(getPackageName());
        battery.setVisibility(allowed ? View.GONE : View.VISIBLE);
        batteryWhy.setVisibility(allowed ? View.GONE : View.VISIBLE);
    }

    private void toggle() {
        if (ServerService.status() == ServerService.Status.STOPPED) ServerService.start(this);
        else ServerService.stop(this);
    }

    private void openBrowser() {
        try {
            startActivity(ServerService.openIntent());
        } catch (ActivityNotFoundException e) {
            state.setText(getString(R.string.no_browser, ServerService.ADDRESS));
        }
    }

    // Google Play restricts this direct request. The app is not on Play, and
    // without the exemption a reply stalls when the phone is locked.
    @SuppressLint("BatteryLife")
    private void askBattery() {
        startActivity(
                new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:" + getPackageName())));
    }

    private TextView text(LinearLayout page, int sp) {
        TextView t = new TextView(this);
        t.setTextSize(sp);
        t.setGravity(Gravity.CENTER);
        page.addView(t, row());
        return t;
    }

    private Button button(LinearLayout page, int label, View.OnClickListener onClick) {
        Button b = new Button(this);
        b.setText(label);
        b.setOnClickListener(onClick);
        page.addView(b, row());
        return b;
    }

    private LinearLayout.LayoutParams row() {
        LinearLayout.LayoutParams p =
                new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        p.setMargins(0, dp(8), 0, dp(8));
        return p;
    }

    private int dp(int n) {
        return Math.round(n * getResources().getDisplayMetrics().density);
    }
}
