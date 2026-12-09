package app.netboost.mobile;

import android.app.NativeActivity;
import android.app.usage.NetworkStatsManager;
import android.app.usage.NetworkStats;
import android.content.Context;
import android.content.pm.PackageManager;
import android.media.AudioManager;
import android.net.ConnectivityManager;
import android.os.Build;
import android.telephony.TelephonyManager;
import android.view.HapticFeedbackConstants;
import java.util.Calendar;
import java.util.Locale;

public final class NetBoostActivity extends NativeActivity {
    public void keyFeedback(boolean sound,boolean haptic) {
        runOnUiThread(() -> {
            if (sound) {
                AudioManager audio=getSystemService(AudioManager.class);
                if (audio!=null) audio.playSoundEffect(AudioManager.FX_KEY_CLICK);
            }
            if (haptic) getWindow().getDecorView().performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY);
        });
    }

    public String dailyTraffic() throws Exception {
        NetworkStatsManager stats=getSystemService(NetworkStatsManager.class);
        if (stats==null) throw new IllegalStateException("Network stats unavailable");
        Calendar start=Calendar.getInstance();
        start.set(Calendar.HOUR_OF_DAY,0); start.set(Calendar.MINUTE,0);
        start.set(Calendar.SECOND,0); start.set(Calendar.MILLISECOND,0);
        long end=System.currentTimeMillis();
        org.json.JSONArray rows=new org.json.JSONArray();
        java.text.SimpleDateFormat format=new java.text.SimpleDateFormat("yyyy-MM-dd",Locale.ROOT);
        for (int i=0;i<30;i++) {
            for(int type:new int[]{ConnectivityManager.TYPE_WIFI,ConnectivityManager.TYPE_MOBILE}) {
                if (type==ConnectivityManager.TYPE_MOBILE && Build.VERSION.SDK_INT<29) continue;
                NetworkStats.Bucket b=stats.querySummaryForDevice(type,null,start.getTimeInMillis(),end);
                if (b==null) continue;
                org.json.JSONArray row=new org.json.JSONArray();
                row.put(format.format(start.getTime())).put(type==ConnectivityManager.TYPE_WIFI?"Wi-Fi":"Mobile")
                    .put(b.getRxBytes()).put(b.getTxBytes());
                rows.put(row);
            }
            end=start.getTimeInMillis();
            start.add(Calendar.DATE,-1);
        }
        return rows.toString();
    }

    public String[] recentPackages() {
        if (android.os.Build.VERSION.SDK_INT >= 26) {
            android.app.AppOpsManager ops=getSystemService(android.app.AppOpsManager.class);
            if (ops==null || ops.checkOpNoThrow(android.app.AppOpsManager.OPSTR_GET_USAGE_STATS,
                    android.os.Process.myUid(),getPackageName())!=android.app.AppOpsManager.MODE_ALLOWED)
                throw new SecurityException("Enable Usage Access");
        }
        android.app.usage.UsageStatsManager stats=getSystemService(android.app.usage.UsageStatsManager.class);
        long end=System.currentTimeMillis();
        java.util.List<android.app.usage.UsageStats> rows=new java.util.ArrayList<>(
            stats.queryAndAggregateUsageStats(end-7L*86400000,end).values());
        rows.sort((a,b)->Long.compare(b.getTotalTimeInForeground(),a.getTotalTimeInForeground()));
        java.util.ArrayList<String> names=new java.util.ArrayList<>();
        for (android.app.usage.UsageStats row:rows) {
            if (row.getTotalTimeInForeground()>0 && !row.getPackageName().equals(getPackageName())) {
                names.add(row.getPackageName());
                if (names.size()==60) break;
            }
        }
        return names.toArray(new String[0]);
    }

    public String radioGeneration() {
        TelephonyManager phone=getSystemService(TelephonyManager.class);
        if (phone==null) return "Unavailable";
        try {
            switch (phone.getDataNetworkType()) {
                case 1: case 2: case 4: case 7: case 11: case 16: return "2G";
                case 3: case 5: case 6: case 8: case 9: case 10: case 12: case 14: case 15: case 17: return "3G";
                case 13: case 19: return "4G";
                case 20: return "5G";
                default: return "Unavailable";
            }
        } catch (SecurityException e) { return "Unavailable without phone-state access"; }
    }
}
