// SPDX-License-Identifier: AGPL-3.0-or-later

package io.github.rustytavern;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.Uri;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.util.Base64;
import android.util.Log;
import java.io.File;
import java.security.KeyStore;
import java.security.cert.Certificate;
import java.util.Collections;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Keeps the server running while the user is in other apps. The server lives
 * in this process, not in a child process, because Android stops child
 * processes of background apps (docs/android.md).
 */
public final class ServerService extends Service {
    static final int PORT = 8800;
    static final String ADDRESS = "http://127.0.0.1:" + PORT;

    enum Status { STOPPED, STARTING, IDLE, BUSY, STOPPING }

    private static final String TAG = "RustyTavern";
    private static final String STOP = "io.github.rustytavern.STOP";
    private static final String CHANNEL = "server";
    private static final int NOTIFICATION = 1;
    /** Work that follows a reply, such as a summary, starts within this time. */
    private static final long AWAKE_AFTER_MS = 10_000;
    /** A job that never ends must not drain the battery for good. */
    private static final long AWAKE_LIMIT_MS = 60 * 60_000;

    // Only touched on the main thread, so these need no locking.
    private static Status status = Status.STOPPED;
    private static String error;
    private static Runnable listener;

    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    /** Starts and stops, one at a time and in order. Outlives the service object. */
    private static final ExecutorService WORK = Executors.newSingleThreadExecutor();

    private PowerManager.WakeLock awake;
    private final Runnable sleep = () -> {
        if (awake.isHeld()) awake.release();
    };

    static Status status() {
        return status;
    }

    /** Why the last start failed, or null. */
    static String error() {
        return error;
    }

    /** One listener, called on the main thread after a change. */
    static void listen(Runnable r) {
        listener = r;
    }

    static void start(Context c) {
        c.startForegroundService(new Intent(c, ServerService.class));
    }

    static void stop(Context c) {
        c.startService(stopIntent(c));
    }

    private static Intent stopIntent(Context c) {
        return new Intent(c, ServerService.class).setAction(STOP);
    }

    static Intent openIntent() {
        return new Intent(Intent.ACTION_VIEW, Uri.parse(ADDRESS)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
    }

    @Override
    public void onCreate() {
        awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "RustyTavern:reply");
        awake.setReferenceCounted(false);
        getSystemService(NotificationManager.class)
                .createNotificationChannel(
                        new NotificationChannel(CHANNEL, getString(R.string.channel), NotificationManager.IMPORTANCE_LOW));
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && STOP.equals(intent.getAction())) {
            if (status == Status.STOPPED) stopSelf();
            else if (status != Status.STOPPING) stopServer();
            return START_NOT_STICKY;
        }
        // Android wants this within seconds of every startForegroundService.
        foreground();
        if (status == Status.STOPPED) startServer();
        // Started again, with no intent, if Android stops the process.
        return START_STICKY;
    }

    private void startServer() {
        error = null;
        set(Status.STARTING);
        String dir = new File(getFilesDir(), "data").getPath();
        WORK.execute(() -> {
            String failed;
            try {
                failed = Native.start(dir, PORT, roots());
            } catch (Throwable t) {
                Log.e(TAG, "start failed", t);
                failed = String.valueOf(t.getMessage());
            }
            String result = failed;
            MAIN.post(() -> {
                if (result != null) {
                    error = result;
                    ended();
                } else {
                    new Thread(this::follow, "server-activity").start();
                }
            });
        });
    }

    /** Runs on its own thread until the server stops. */
    private void follow() {
        // It answered, so it was at least idle. Starting from "stopped" would
        // wait forever if it has ended since.
        int now = Native.IDLE;
        MAIN.post(() -> onActivity(Native.IDLE));
        while (now != Native.STOPPED) {
            now = Native.nextActivity(now);
            int activity = now;
            // Taken on this thread: the phone could fall asleep before the
            // main thread gets to it.
            if (activity == Native.BUSY) awake.acquire(AWAKE_LIMIT_MS);
            MAIN.post(() -> onActivity(activity));
        }
    }

    private void onActivity(int activity) {
        MAIN.removeCallbacks(sleep);
        if (activity == Native.STOPPED) {
            ended();
            return;
        }
        if (activity == Native.IDLE) MAIN.postDelayed(sleep, AWAKE_AFTER_MS);
        if (status != Status.STOPPING) set(activity == Native.BUSY ? Status.BUSY : Status.IDLE);
    }

    private void stopServer() {
        set(Status.STOPPING);
        WORK.execute(Native::stop);
    }

    private void ended() {
        sleep.run();
        status = Status.STOPPED;
        stopForeground(STOP_FOREGROUND_REMOVE);
        stopSelf();
        if (listener != null) listener.run();
    }

    private void set(Status s) {
        status = s;
        foreground();
        if (listener != null) listener.run();
    }

    private void foreground() {
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTIFICATION, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        } else {
            startForeground(NOTIFICATION, notification());
        }
    }

    private Notification notification() {
        int immutable = PendingIntent.FLAG_IMMUTABLE;
        PendingIntent app = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class), immutable);
        PendingIntent open = PendingIntent.getActivity(this, 1, openIntent(), immutable);
        PendingIntent stop = PendingIntent.getService(this, 2, stopIntent(this), immutable);
        Notification.Builder n = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.notification)
                .setContentTitle(getString(R.string.app_name))
                .setContentText(describe(this))
                .setContentIntent(app)
                .setOngoing(true)
                .addAction(new Notification.Action.Builder(null, getString(R.string.open), open).build())
                .addAction(new Notification.Action.Builder(null, getString(R.string.stop), stop).build());
        // Otherwise Android waits 10 seconds before it shows the notification.
        if (Build.VERSION.SDK_INT >= 31) n.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE);
        return n.build();
    }

    static String describe(Context c) {
        switch (status) {
            case STARTING:
                return c.getString(R.string.status_starting);
            case STOPPING:
                return c.getString(R.string.status_stopping);
            case IDLE:
                return c.getString(R.string.status_running, ADDRESS);
            case BUSY:
                return c.getString(R.string.status_busy);
            default:
                return c.getString(R.string.status_stopped);
        }
    }

    /** The authorities this phone trusts, the user's own included, as PEM. */
    private static String roots() {
        StringBuilder pem = new StringBuilder();
        try {
            KeyStore store = KeyStore.getInstance("AndroidCAStore");
            store.load(null);
            for (String alias : Collections.list(store.aliases())) {
                Certificate cert = store.getCertificate(alias);
                if (cert == null) continue;
                pem.append("-----BEGIN CERTIFICATE-----\n")
                        .append(Base64.encodeToString(cert.getEncoded(), Base64.DEFAULT))
                        .append("-----END CERTIFICATE-----\n");
            }
        } catch (Exception e) {
            // The server falls back to its compiled-in list.
            Log.w(TAG, "could not read the phone's certificate authorities", e);
        }
        return pem.toString();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
