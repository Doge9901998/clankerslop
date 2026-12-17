package dev.tp7.player;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.app.NativeActivity;
import android.content.ClipData;
import android.content.Context;
import android.content.DialogInterface;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Process;
import android.provider.OpenableColumns;
import android.text.InputType;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.widget.EditText;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.Charset;
import java.util.ArrayList;
import java.util.List;

/**
 * The native app plus the few things only Java can do: the system file picker, text entry,
 * the microphone permission and opening links. Answers go to Rust as small files in files/inbox
 * (see rust/tp7-app/src/platform.rs).
 */
public class MainActivity extends NativeActivity {
    private static final int PICK = 1;
    private static final int MIC = 2;
    private static final int NOTIFY = 3;
    private static int sequence;
    private boolean asked;

    /** Called from Rust: the "+ FILES" button. */
    public void pickFiles() {
        runOnUiThread(new Runnable() {
            public void run() {
                Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                i.addCategory(Intent.CATEGORY_OPENABLE);
                i.setType("*/*");
                i.putExtra(Intent.EXTRA_MIME_TYPES, new String[] {"audio/*", "application/ogg", "video/mp4", "video/webm", "video/x-matroska"});
                i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
                try {
                    startActivityForResult(i, PICK);
                } catch (RuntimeException e) {
                    reply("error", "No file picker on this device.");
                }
            }
        });
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PICK || result != Activity.RESULT_OK || data == null) {
            return;
        }
        final List<Uri> uris = new ArrayList<Uri>();
        ClipData clip = data.getClipData();
        if (clip != null) {
            for (int n = 0; n < clip.getItemCount(); n++) {
                uris.add(clip.getItemAt(n).getUri());
            }
        } else if (data.getData() != null) {
            uris.add(data.getData());
        }
        // copying can take a while (cloud documents), so not on the UI thread
        new Thread(new Runnable() {
            public void run() {
                StringBuilder paths = new StringBuilder();
                int failed = 0;
                for (Uri u : uris) {
                    try {
                        paths.append(importFile(u).getAbsolutePath()).append('\n');
                    } catch (Exception e) {
                        failed++;
                    }
                }
                if (paths.length() > 0) {
                    reply("files", paths.toString());
                }
                if (failed > 0) {
                    reply("error", "Could not copy " + failed + " file(s). Is the storage full?");
                }
            }
        }).start();
    }

    /** Copy a picked document into files/library so it stays playable after a restart. */
    private File importFile(Uri uri) throws IOException {
        String name = null;
        long size = -1;
        Cursor c = getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE}, null, null, null);
        if (c != null) {
            try {
                if (c.moveToFirst()) {
                    name = c.getString(0);
                    if (!c.isNull(1)) {
                        size = c.getLong(1);
                    }
                }
            } finally {
                c.close();
            }
        }
        if (name == null || name.isEmpty()) {
            name = "track";
        }
        name = name.replace('/', '_').replace('\n', ' ').replace('\r', ' ');
        if (name.startsWith(".")) {
            name = "_" + name;
        }
        File dir = new File(getFilesDir(), "library");
        dir.mkdirs();
        int dot = name.lastIndexOf('.');
        String stem = dot > 0 ? name.substring(0, dot) : name;
        String ext = dot > 0 ? name.substring(dot) : "";
        File out = new File(dir, name);
        for (int n = 2; out.exists(); n++) {
            if (out.length() == size) {
                return out; // the same file picked again
            }
            out = new File(dir, stem + " (" + n + ")" + ext);
        }
        File part = File.createTempFile("import", ".part", dir);
        try {
            InputStream in = getContentResolver().openInputStream(uri);
            if (in == null) {
                throw new IOException("cannot open");
            }
            try {
                OutputStream os = new FileOutputStream(part);
                try {
                    byte[] buf = new byte[1 << 16];
                    for (int n; (n = in.read(buf)) > 0; ) {
                        os.write(buf, 0, n);
                    }
                } finally {
                    os.close();
                }
            } finally {
                in.close();
            }
            if (!part.renameTo(out)) {
                throw new IOException("cannot rename");
            }
        } finally {
            part.delete();
        }
        return out;
    }

    /** Called from Rust: a text box, because the soft keyboard cannot type into the native surface. */
    public void prompt(final String kind, final String title, final String current) {
        runOnUiThread(new Runnable() {
            public void run() {
                final EditText box = new EditText(MainActivity.this);
                int type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
                type |= "key".equals(kind) ? InputType.TYPE_TEXT_VARIATION_PASSWORD : InputType.TYPE_TEXT_VARIATION_URI;
                box.setInputType(type);
                box.setText(current);
                new AlertDialog.Builder(MainActivity.this)
                        .setTitle(title)
                        .setView(box)
                        .setPositiveButton(android.R.string.ok, new DialogInterface.OnClickListener() {
                            public void onClick(DialogInterface d, int which) {
                                reply(kind, box.getText().toString());
                            }
                        })
                        .setNegativeButton(android.R.string.cancel, null)
                        .show();
            }
        });
    }

    /** Called from Rust before recording. Asks if needed; the user then presses REC again. */
    public boolean micAllowed() {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        runOnUiThread(new Runnable() {
            public void run() {
                requestPermissions(new String[] {Manifest.permission.RECORD_AUDIO}, MIC);
            }
        });
        return false;
    }

    /** Called from Rust: update downloads. */
    public void openUrl(final String url) {
        runOnUiThread(new Runnable() {
            public void run() {
                try {
                    startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
                } catch (RuntimeException e) {
                    reply("error", "No app can open that link.");
                }
            }
        });
    }

    /** Called from Rust whenever playing / paused / recording or the track changes. */
    public void setPlayback(final String state, final String title) {
        runOnUiThread(new Runnable() {
            public void run() {
                boolean active = "play".equals(state) || "rec".equals(state);
                if (active && !asked && Build.VERSION.SDK_INT >= 33
                        && checkSelfPermission("android.permission.POST_NOTIFICATIONS") != PackageManager.PERMISSION_GRANTED) {
                    asked = true;
                    requestPermissions(new String[] {"android.permission.POST_NOTIFICATIONS"}, NOTIFY);
                }
            }
        });
        PlaybackService.update(getApplicationContext(), state, title);
    }

    private void reply(String kind, String body) {
        reply(this, kind, body);
    }

    static synchronized void reply(Context context, String kind, String body) {
        File dir = new File(context.getFilesDir(), "inbox");
        dir.mkdirs();
        String name = System.currentTimeMillis() + "-" + (sequence++);
        File tmp = new File(dir, name + ".tmp");
        try {
            OutputStream os = new FileOutputStream(tmp);
            try {
                os.write((kind + "\n" + body).getBytes(Charset.forName("UTF-8")));
            } finally {
                os.close();
            }
            tmp.renameTo(new File(dir, name + ".msg"));
        } catch (IOException ignored) {
            tmp.delete();
        }
    }

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        // draw under the camera hole too, instead of leaving a black strip beside it
        if (Build.VERSION.SDK_INT >= 28) {
            WindowManager.LayoutParams lp = getWindow().getAttributes();
            lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            getWindow().setAttributes(lp);
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        hideSystemBars();
    }

    /** The bars come back after dialogs, the file picker or a swipe; hide them again. */
    @Override
    public void onWindowFocusChanged(boolean focus) {
        super.onWindowFocusChanged(focus);
        if (focus) {
            hideSystemBars();
        }
    }

    /** Full screen: no status bar, no navigation bar. A swipe from the edge shows them briefly. */
    @SuppressWarnings("deprecation")
    private void hideSystemBars() {
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
            WindowInsetsController c = getWindow().getDecorView().getWindowInsetsController();
            if (c != null) {
                c.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                c.hide(WindowInsets.Type.systemBars());
            }
        } else {
            getWindow().getDecorView().setSystemUiVisibility(View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                    | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_LAYOUT_STABLE);
        }
    }

    /** Back leaves the player running, like other music apps. */
    @Override
    public void onBackPressed() {
        moveTaskToBack(true);
    }

    @Override
    protected void onDestroy() {
        stopService(new Intent(this, PlaybackService.class));
        super.onDestroy();
        // the native event loop cannot be created twice in one process
        if (!isChangingConfigurations()) {
            Process.killProcess(Process.myPid());
        }
    }
}
