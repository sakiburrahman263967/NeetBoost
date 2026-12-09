package app.netboost.mobile;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.net.TrafficStats;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;

public final class SpeedMeterService extends Service {
    private static final String CHANNEL_ID = "netboost.live-meter";
    private static final int NOTIFICATION_ID = 7401;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private long previousRx = -1;
    private long previousTx = -1;
    private long previousAt = 0;
    private double down=-1, up=-1;

    private final Runnable update = new Runnable() {
        @Override public void run() {
            long now = android.os.SystemClock.elapsedRealtime();
            long rx = TrafficStats.getTotalRxBytes();
            long tx = TrafficStats.getTotalTxBytes();
            String text = "Waiting for device traffic";
            if (previousAt > 0 && now > previousAt && now-previousAt<=15000 && previousRx>=0 && previousTx>=0 && rx >= previousRx && tx >= previousTx) {
                double seconds = (now - previousAt) / 1000.0;
                double dr=(rx-previousRx)/seconds, ur=(tx-previousTx)/seconds;
                down=down<0 ? dr : down*0.65+dr*0.35;
                up=up<0 ? ur : up*0.65+ur*0.35;
                text = "↓ " + rate(down) + "  ↑ " + rate(up);
            } else { down=-1; up=-1; }
            previousRx = rx;
            previousTx = tx;
            previousAt = now;
            NotificationManager manager = getSystemService(NotificationManager.class);
            if (manager != null) {
                manager.notify(NOTIFICATION_ID, notification(text));
            }
            handler.postDelayed(this, 1000);
        }
    };

    @Override public void onCreate() {
        super.onCreate();
        createChannel();
        startForeground(NOTIFICATION_ID, notification("Measuring device-wide traffic"));
        handler.post(update);
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        return START_STICKY;
    }

    @Override public void onDestroy() {
        handler.removeCallbacks(update);
        super.onDestroy();
    }

    @Override public IBinder onBind(Intent intent) {
        return null;
    }

    private Notification notification(String detail) {
        Notification.Builder builder = Build.VERSION.SDK_INT >= 26
            ? new Notification.Builder(this, CHANNEL_ID)
            : new Notification.Builder(this);
        builder.setContentTitle("NetBoost live meter")
            .setContentText(detail)
            .setSmallIcon(android.R.drawable.stat_notify_sync_noanim)
            .setOngoing(true)
            .setOnlyAlertOnce(true);
        return builder.build();
    }

    private void createChannel() {
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID, "Live network meter", NotificationManager.IMPORTANCE_LOW);
            channel.setDescription("Shows current device network traffic");
            NotificationManager manager = getSystemService(NotificationManager.class);
            if (manager != null) manager.createNotificationChannel(channel);
        }
    }

    private static String rate(double bytesPerSecond) {
        if (bytesPerSecond >= 1_000_000) return String.format(java.util.Locale.US, "%.1f MB/s", bytesPerSecond / 1_000_000);
        if (bytesPerSecond >= 1_000) return String.format(java.util.Locale.US, "%.0f KB/s", bytesPerSecond / 1_000);
        return String.format(java.util.Locale.US, "%.0f B/s", bytesPerSecond);
    }
}
