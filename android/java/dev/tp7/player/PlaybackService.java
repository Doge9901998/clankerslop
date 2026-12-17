package dev.tp7.player;

import android.Manifest;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.media.AudioManager;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.os.Process;

/**
 * Keeps the process (and so the Rust player) alive with the screen off: a foreground service with a
 * media notification, a wake lock while sound is playing, and the usual manners - pause when
 * headphones are unplugged or another app takes the audio.
 */
public class PlaybackService extends Service {
    private static final String CHANNEL = "playback";
    private static final int ID = 1;

    private PowerManager.WakeLock wake;
    private boolean focused;
    private boolean noisyRegistered;

    private final AudioManager.OnAudioFocusChangeListener focus = new AudioManager.OnAudioFocusChangeListener() {
        public void onAudioFocusChange(int change) {
            if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
                focused = false;
                MainActivity.reply(PlaybackService.this, "media", "pause");
            }
        }
    };

    private final BroadcastReceiver noisy = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            MainActivity.reply(context, "media", "pause");
        }
    };

    static void update(Context context, String state, String title) {
        Intent i = new Intent(context, PlaybackService.class).putExtra("state", state).putExtra("title", title);
        try {
            if (state.equals("play") || state.equals("rec")) {
                if (Build.VERSION.SDK_INT >= 26) {
                    context.startForegroundService(i);
                } else {
                    context.startService(i);
                }
            } else if (running) {
                if (state.equals("stop")) {
                    context.stopService(i);
                } else {
                    context.startService(i);
                }
            }
        } catch (RuntimeException e) {
            // Android refuses to start a service from the background; playback simply goes on without it
            android.util.Log.w("tp7", "playback service: " + e);
        }
    }

    private static volatile boolean running;

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null) {
            stopSelf();
            return START_NOT_STICKY;
        }
        String command = intent.getStringExtra("command");
        if (command != null) {
            MainActivity.reply(this, "media", command);
            return START_NOT_STICKY;
        }
        String state = intent.getStringExtra("state");
        if (state == null) {
            return START_NOT_STICKY;
        }
        boolean rec = state.equals("rec");
        boolean active = rec || state.equals("play");
        show(intent.getStringExtra("title"), active, rec);
        running = true;
        hold(active);
        return START_NOT_STICKY;
    }

    private PendingIntent button(int request, String command) {
        Intent i = new Intent(this, PlaybackService.class).putExtra("command", command);
        return PendingIntent.getService(this, request, i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    @SuppressWarnings("deprecation")
    private void show(String title, boolean active, boolean rec) {
        NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
        Notification.Builder b;
        if (Build.VERSION.SDK_INT >= 26) {
            nm.createNotificationChannel(new NotificationChannel(CHANNEL, "Playback", NotificationManager.IMPORTANCE_LOW));
            b = new Notification.Builder(this, CHANNEL);
        } else {
            b = new Notification.Builder(this);
        }
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class),
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        b.setSmallIcon(android.R.drawable.ic_media_play)
                .setContentTitle(title == null || title.isEmpty() ? "TP-7" : title)
                .setContentText(rec ? "Recording" : active ? "Playing" : "Paused")
                .setContentIntent(open)
                .setOnlyAlertOnce(true)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setOngoing(active)
                .addAction(android.R.drawable.ic_media_previous, "Previous", button(1, "prev"))
                .addAction(active ? android.R.drawable.ic_media_pause : android.R.drawable.ic_media_play,
                        active ? "Pause" : "Play", button(2, "toggle"))
                .addAction(android.R.drawable.ic_media_next, "Next", button(3, "next"))
                .setStyle(new Notification.MediaStyle().setShowActionsInCompactView(0, 1, 2));
        Notification n = b.build();
        if (Build.VERSION.SDK_INT >= 29) {
            int type = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK;
            if (rec && Build.VERSION.SDK_INT >= 30
                    && checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
                type |= ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE;
            }
            startForeground(ID, n, type);
        } else {
            startForeground(ID, n);
        }
    }

    @SuppressWarnings("deprecation")
    private void hold(boolean active) {
        if (wake == null) {
            PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
            wake = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tp7:playback");
            wake.setReferenceCounted(false);
        }
        if (active) {
            wake.acquire();
            if (!focused) {
                AudioManager am = (AudioManager) getSystemService(AUDIO_SERVICE);
                focused = am.requestAudioFocus(focus, AudioManager.STREAM_MUSIC, AudioManager.AUDIOFOCUS_GAIN)
                        == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
            }
            if (!noisyRegistered) {
                registerReceiver(noisy, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
                noisyRegistered = true;
            }
        } else if (wake.isHeld()) {
            wake.release();
        }
    }

    /** Swiped away from the recent apps: stop for real. */
    @Override
    public void onTaskRemoved(Intent rootIntent) {
        stopSelf();
        Process.killProcess(Process.myPid());
    }

    @SuppressWarnings("deprecation")
    @Override
    public void onDestroy() {
        running = false;
        if (wake != null && wake.isHeld()) {
            wake.release();
        }
        if (noisyRegistered) {
            unregisterReceiver(noisy);
        }
        ((AudioManager) getSystemService(AUDIO_SERVICE)).abandonAudioFocus(focus);
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
