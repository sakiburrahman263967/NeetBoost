package app.netboost.mobile;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.Comparator;
import java.util.Locale;

public final class StorageActivity extends Activity {
    private static final int SELECT_FOLDER = 7403;
    private static final String[] FIELDS = {
        Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME,
        Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE, Document.COLUMN_FLAGS
    };

    private static final class Entry {
        final Uri uri;
        final String name;
        final long bytes;
        final boolean deletable;

        Entry(Uri uri, String name, long bytes, boolean deletable) {
            this.uri = uri;
            this.name = name;
            this.bytes = bytes;
            this.deletable = deletable;
        }
    }

    private static final int MAX_DOCUMENTS = 12000;
    private static final class Scan {
        final ArrayList<Entry> entries = new ArrayList<>();
        final HashSet<String> seen = new HashSet<>();
        int examined;
        int skipped;
        boolean partial;
    }

    private long visit(Uri tree,String folder,String path,int depth,Scan scan) {
        if (isDestroyed() || scan.examined >= MAX_DOCUMENTS || depth > 32) {
            scan.partial = true;
            return -1;
        }
        Uri children=DocumentsContract.buildChildDocumentsUriUsingTree(tree,folder);
        long total=0;
        boolean complete=true;
        int count=0;
        try (Cursor c=getContentResolver().query(children,FIELDS,null,null,null)) {
            if (c==null) throw new IllegalStateException("Folder unavailable");
            while (c.moveToNext()) {
                if (isDestroyed() || ++scan.examined > MAX_DOCUMENTS) {scan.partial=true; complete=false; break;}
                count++;
                String id=c.getString(0);
                if (!scan.seen.add(id)) {complete=false; continue;}
                String name=path+c.getString(1);
                Uri uri=DocumentsContract.buildDocumentUriUsingTree(tree,id);
                boolean folderEntry=Document.MIME_TYPE_DIR.equals(c.getString(2));
                long bytes=folderEntry ? visit(tree,id,name+"/",depth+1,scan) : c.isNull(3)?-1:c.getLong(3);
                String lower=name.toLowerCase(Locale.ROOT);
                String type=folderEntry?"Folder":lower.endsWith(".apk")?"APK":lower.endsWith(".tmp") || lower.endsWith(".temp") || lower.endsWith(".part")?"Temporary":"File";
                if (folderEntry && bytes==0) type="Folder (0 known bytes)";
                scan.entries.add(new Entry(uri,type+" · "+name,bytes,
                    !folderEntry && (c.getInt(4)&Document.FLAG_SUPPORTS_DELETE)!=0));
                if (bytes<0) complete=false; else total+=bytes;
            }
        } catch (RuntimeException error) {scan.skipped++; return -1;}
        if (count==0 && depth>0) scan.entries.add(new Entry(
            DocumentsContract.buildDocumentUriUsingTree(tree,folder),"Empty folder · "+path,0,false));
        return complete?total:-1;
    }

    @Override public void onCreate(Bundle savedState) {
        super.onCreate(savedState);
        if (savedState == null) {
            startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), SELECT_FOLDER);
        }
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != SELECT_FOLDER || result != RESULT_OK || data == null || data.getData() == null) {
            finish();
            return;
        }
        loadFolder(data.getData());
    }

    private void loadFolder(Uri folder) {
        new Thread(() -> {
            try {
                Scan scan=new Scan();
                String root=DocumentsContract.getTreeDocumentId(folder);
                scan.seen.add(root);
                visit(folder,root,"",0,scan);
                scan.entries.sort(Comparator.comparingLong((Entry entry) -> entry.bytes).reversed());
                runOnUiThread(() -> showFiles(folder, scan));
            } catch (Exception error) {
                runOnUiThread(() -> message("Storage", "Android could not read this folder.", this::finish));
            }
        }, "NetBoost folder listing").start();
    }

    private void showFiles(Uri folder, Scan scan) {
        ArrayList<Entry> entries=scan.entries;
        if (isFinishing() || isDestroyed()) return;
        if (entries.isEmpty()) {
            message("Storage", scan.skipped>0 ? "Could not read this folder." : "This folder is empty.", this::finish);
            return;
        }
        CharSequence[] rows = new CharSequence[Math.min(500,entries.size())];
        for (int index = 0; index < rows.length; index++) {
            Entry entry = entries.get(index);
            String size = entry.bytes < 0 ? "Size unavailable"
                : String.format(Locale.ROOT, "%.2f MB", entry.bytes / 1_000_000.0);
            rows[index] = entry.name + " · " + size;
        }
        new AlertDialog.Builder(this).setTitle("Largest "+rows.length+" items"+(scan.partial || scan.skipped>0 ? " · partial scan" : ""))
            .setItems(rows, (dialog, index) -> confirmDelete(folder, entries.get(index)))
            .setNegativeButton("Close", (dialog, which) -> finish())
            .setOnCancelListener(dialog -> finish()).show();
    }

    private void confirmDelete(Uri folder, Entry entry) {
        if (!entry.deletable) {
            message("Storage", "Folders and read-only items can be inspected here. Select a writable file to delete it.", () -> loadFolder(folder));
            return;
        }
        new AlertDialog.Builder(this).setTitle("Permanently delete this file?")
            .setMessage(entry.name)
            .setNegativeButton("Cancel", (dialog, which) -> loadFolder(folder))
            .setOnCancelListener(dialog -> loadFolder(folder))
            .setPositiveButton("Delete", (dialog, which) -> new Thread(() -> {
                boolean deleted;
                try {
                    deleted = DocumentsContract.deleteDocument(getContentResolver(), entry.uri);
                } catch (Exception error) {
                    deleted = false;
                }
                final String result = deleted ? "File deleted." : "Android could not delete this file.";
                runOnUiThread(() -> message("Storage", result, () -> loadFolder(folder)));
            }, "NetBoost file removal").start()).show();
    }

    private void message(String title, String detail, Runnable next) {
        if (isFinishing() || isDestroyed()) return;
        new AlertDialog.Builder(this).setTitle(title).setMessage(detail)
            .setPositiveButton("OK", (dialog, which) -> next.run())
            .setOnCancelListener(dialog -> next.run()).show();
    }
}
