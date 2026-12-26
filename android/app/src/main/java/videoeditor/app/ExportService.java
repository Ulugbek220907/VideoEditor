package videoeditor.app;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.util.Log;

/** Keeps an export going while people use other apps or the screen is off, and
 * shows how far it is in the notifications. The work itself is done by the
 * library; this only tells Android to leave the app running.
 *
 * Everything but {@link #stopped} is used on the main thread only. */
public final class ExportService extends Service {
    private static final String WORKING = "working";
    private static final String READY = "ready";
    private static final int WORKING_NOTE = 1;
    private static final int READY_NOTE = 2;
    private static final String STOP = "stop";
    /** Android allows this much in a day. */
    private static final long LONGEST = 6 * 60 * 60 * 1000L;

    /** Whether "Cancel" was tapped in the notification. */
    static volatile boolean stopped;
    private static boolean wanted;
    private static int percent;
    private static ExportService running;

    private PowerManager.WakeLock awake;

    static void begin(Context context) {
        wanted = true;
        stopped = false;
        percent = 0;
        NotificationManager notes = context.getSystemService(NotificationManager.class);
        notes.createNotificationChannel(new NotificationChannel(WORKING,
                Words.of(context, R.string.channel_working), NotificationManager.IMPORTANCE_LOW));
        notes.createNotificationChannel(new NotificationChannel(READY,
                Words.of(context, R.string.channel_ready), NotificationManager.IMPORTANCE_DEFAULT));
        try {
            context.startForegroundService(new Intent(context, ExportService.class));
        } catch (RuntimeException e) {
            // Then it goes on for as long as the app is in front.
            Log.w("editor", "exporting without a service: " + e);
        }
    }

    static void progress(int now) {
        percent = now;
        if (running != null) {
            running.getSystemService(NotificationManager.class).notify(WORKING_NOTE, running.note());
        }
    }

    static void end() {
        wanted = false;
        if (running != null) {
            running.finish();
        }
    }

    /** Says that the export is over, to someone who is not looking at it. */
    static void tell(Context context, String title) {
        context.getSystemService(NotificationManager.class).notify(READY_NOTE,
                new Notification.Builder(context, READY)
                        .setSmallIcon(R.drawable.note)
                        .setColor(context.getColor(R.color.accent))
                        .setContentTitle(title)
                        .setContentText(Words.of(context, R.string.note_open))
                        .setContentIntent(open(context))
                        .setAutoCancel(true)
                        .build());
    }

    /** The app is in front, which says it better. */
    static void told(Context context) {
        context.getSystemService(NotificationManager.class).cancel(READY_NOTE);
    }

    private static PendingIntent open(Context context) {
        Intent app = new Intent(context, MainActivity.class)
                .setAction(Intent.ACTION_MAIN)
                .addCategory(Intent.CATEGORY_LAUNCHER)
                .setFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return PendingIntent.getActivity(context, 0, app, PendingIntent.FLAG_IMMUTABLE);
    }

    private Notification note() {
        PendingIntent stop = PendingIntent.getService(this, 0,
                new Intent(this, ExportService.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(this, WORKING)
                .setSmallIcon(R.drawable.note)
                .setColor(getColor(R.color.accent))
                .setContentTitle(Words.of(this, stopped ? R.string.note_stopping : R.string.note_working))
                .setProgress(100, percent, percent == 0)
                .setContentIntent(open(this))
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .addAction(new Notification.Action.Builder(null, Words.of(this, R.string.note_cancel), stop).build())
                .build();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int id) {
        if (intent != null && STOP.equals(intent.getAction())) {
            stopped = true;
            if (running == null) {
                stopSelf();
            } else {
                progress(percent);
            }
            return START_NOT_STICKY;
        }
        // Android insists on this within seconds of the start, also when the
        // export is over already.
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
                startForeground(WORKING_NOTE, note(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING);
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(WORKING_NOTE, note(), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            } else {
                startForeground(WORKING_NOTE, note());
            }
        } catch (RuntimeException e) {
            // For one, when the day's hours are used up.
            Log.w("editor", "exporting without a service: " + e);
            stopSelf();
            return START_NOT_STICKY;
        }
        running = this;
        if (!wanted) {
            finish();
            return START_NOT_STICKY;
        }
        if (awake == null) {
            awake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "videoeditor:export");
            awake.acquire(LONGEST);
        }
        return START_NOT_STICKY;
    }

    private void finish() {
        stopForeground(STOP_FOREGROUND_REMOVE);
        stopSelf();
        release();
    }

    private void release() {
        if (running == this) {
            running = null;
        }
        if (awake != null && awake.isHeld()) {
            awake.release();
        }
        awake = null;
    }

    /** The day's hours are used up. The export goes on when the app is opened. */
    @Override
    public void onTimeout(int id, int type) {
        finish();
    }

    @Override
    public void onDestroy() {
        release();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
