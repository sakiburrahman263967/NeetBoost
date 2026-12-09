package app.netboost.mobile;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Bundle;
import java.io.*;
import java.util.Locale;

public final class DocumentActivity extends Activity {
    static { System.loadLibrary("netboost_app"); }
    private static native int mergeHistory(String directory, byte[] bytes);
    private String action;
    private String name;
    private String mime;

    @Override public void onCreate(Bundle saved) {
        super.onCreate(saved);
        action = getIntent().getStringExtra("action");
        if (action == null) { finish(); return; }
        switch (action) {
            case "receipt": name="netboost-receipt.png"; mime="image/png"; break;
            case "pdf": name="isp-report.pdf"; mime="application/pdf"; break;
            case "csv": name="speed-history.csv"; mime="text/csv"; break;
            case "json": case "import": name="speed-history.json"; mime="application/json"; break;
            default: finish(); return;
        }
        if (saved != null) return;
        boolean read = action.equals("import");
        Intent picker = new Intent(read ? Intent.ACTION_OPEN_DOCUMENT : Intent.ACTION_CREATE_DOCUMENT);
        picker.addCategory(Intent.CATEGORY_OPENABLE);
        picker.setType(read ? "*/*" : mime);
        if (!read) picker.putExtra(Intent.EXTRA_TITLE,name);
        try { startActivityForResult(picker,1); }
        catch (RuntimeException error) { result("The system document picker is unavailable."); }
    }

    @Override protected void onActivityResult(int code,int status,Intent data) {
        super.onActivityResult(code,status,data);
        if (code!=1 || status!=RESULT_OK || data==null || data.getData()==null) { finish(); return; }
        Uri uri=data.getData();
        new Thread(() -> {
            try {
                if (action.equals("import")) {
                    try (InputStream in=getContentResolver().openInputStream(uri);
                         ByteArrayOutputStream bytes=new ByteArrayOutputStream()) {
                        if (in==null) throw new IOException("Could not open backup");
                        copy(in,bytes,8*1024*1024);
                        int count=mergeHistory(getFilesDir().getAbsolutePath(),bytes.toByteArray());
                        if (count<0) throw new IOException("Invalid backup or database unavailable");
                        result(count+" new test(s) imported.");
                    }
                } else {
                    try (OutputStream out=getContentResolver().openOutputStream(uri,"wt")) {
                        if (out==null) throw new IOException("Could not write document");
                        if (action.equals("receipt")) receipt(out);
                        else try (InputStream in=new FileInputStream(new File(getFilesDir(),name))) { copy(in,out,Long.MAX_VALUE); }
                    }
                    if (action.equals("receipt")) runOnUiThread(() -> {
                        Intent share=new Intent(Intent.ACTION_SEND).setType(mime);
                        share.putExtra(Intent.EXTRA_STREAM,uri);
                        share.setClipData(ClipData.newRawUri("NetBoost receipt",uri));
                        share.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                        try { startActivity(Intent.createChooser(share,"Share NetBoost receipt")); finish(); }
                        catch (RuntimeException e) { result("Receipt saved."); }
                    }); else result("Saved "+name);
                }
            } catch (Exception error) { result("Could not complete action: "+error.getMessage()); }
        },"NetBoost documents").start();
    }

    private static void copy(InputStream in,OutputStream out,long limit) throws IOException {
        byte[] buf=new byte[16384]; long count=0; int n;
        while ((n=in.read(buf))!=-1) {
            count+=n;
            if (count>limit) throw new IOException("Backup exceeds 8 MiB");
            out.write(buf,0,n);
        }
    }

    private void receipt(OutputStream out) throws IOException {
        String detail=getIntent().getStringExtra("detail");
        if (detail==null) throw new IOException("No test selected");
        Bitmap bitmap=Bitmap.createBitmap(880,630,Bitmap.Config.ARGB_8888);
        try {
            Canvas canvas=new Canvas(bitmap);
            canvas.drawColor(Color.rgb(251,248,236));
            Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);
            p.setTypeface(Typeface.create(Typeface.MONOSPACE,Typeface.BOLD));
            p.setColor(Color.rgb(179,54,44)); p.setTextSize(42);
            canvas.drawText("NETBOOST / TEST RECEIPT",44,82,p);
            p.setColor(Color.rgb(30,30,30)); p.setTextSize(32);
            int y=166;
            for (String line:detail.split("\n")) { canvas.drawText(line.toUpperCase(Locale.ROOT),44,y,p); y+=62; }
            if (!bitmap.compress(Bitmap.CompressFormat.PNG,100,out)) throw new IOException("Could not encode PNG");
        } finally { bitmap.recycle(); }
    }

    private void result(String message) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed()) return;
            new AlertDialog.Builder(this).setMessage(message).setPositiveButton("OK",(d,w)->finish())
                .setOnCancelListener(d->finish()).show();
        });
    }
}
