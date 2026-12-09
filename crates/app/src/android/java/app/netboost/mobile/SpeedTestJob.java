package app.netboost.mobile;

import android.app.job.JobParameters;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.os.Build;
import android.app.job.JobService;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import java.util.concurrent.atomic.AtomicBoolean;

public final class SpeedTestJob extends JobService {
    static { System.loadLibrary("netboost_app"); }

    private final Handler main = new Handler(Looper.getMainLooper());
    private AtomicBoolean active;
    private static native int runTest(String dataDirectory, AtomicBoolean cancelled, String transport);

    @Override public boolean onStartJob(JobParameters parameters) {
        ConnectivityManager connectivity=getSystemService(ConnectivityManager.class);
        if (connectivity==null) return false;
        Network network=Build.VERSION.SDK_INT>=28 ? parameters.getNetwork() : connectivity.getActiveNetwork();
        NetworkCapabilities caps=network==null ? null : connectivity.getNetworkCapabilities(network);
        if (caps==null || !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
                || !connectivity.bindProcessToNetwork(network)) return false;
        String transport=caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)?"WI-FI":
            caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)?"CELLULAR":
            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)?"ETHERNET":"OTHER";
        AtomicBoolean cancelled = new AtomicBoolean();
        if (active != null) active.set(true);
        active = cancelled;
        String directory = getFilesDir().getAbsolutePath();
        new Thread(() -> {
            int outcome=runTest(directory,cancelled,transport);
            if (outcome<0 && !cancelled.get()) {
                Log.w("NetBoost", "Scheduled test did not save a result");
            }
            main.post(() -> {
                if (active == cancelled) {
                    if (outcome==1 && !cancelled.get()) showDrop();
                    connectivity.bindProcessToNetwork(null);
                    active = null;
                    jobFinished(parameters, false);
                }
            });
        }, "NetBoost scheduled test").start();
        return true;
    }

    private void showDrop() {
        NotificationManager manager=getSystemService(NotificationManager.class);
        if (manager==null || !manager.areNotificationsEnabled()) return;
        String channel="netboost.speed-alerts";
        manager.createNotificationChannel(new NotificationChannel(channel,"Speed alerts",NotificationManager.IMPORTANCE_DEFAULT));
        manager.notify(7405,new Notification.Builder(this,channel).setContentTitle("NetBoost speed drop")
            .setContentText("The scheduled download was below your ISP plan threshold. Open History for details.")
            .setSmallIcon(android.R.drawable.stat_notify_error).setAutoCancel(true).build());
    }

    @Override public boolean onStopJob(JobParameters parameters) {
        if (active != null) active.set(true);
        active = null;
        // Android will retain the normal periodic schedule.
        return false;
    }

    @Override public void onDestroy() {
        if (active != null) active.set(true);
        active = null;
        super.onDestroy();
    }
}
