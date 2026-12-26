package videoeditor.app;

import android.Manifest;
import android.annotation.SuppressLint;
import android.app.Dialog;
import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.ColorSpace;
import android.graphics.ImageDecoder;
import android.graphics.Paint;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.Process;
import android.os.ext.SdkExtensions;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.webkit.MimeTypeMap;
import android.widget.Button;
import android.widget.EditText;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * The app's window. Everything on it is drawn by the Rust library; this class
 * only does what needs Java: the system's photo picker, typing with the
 * on-screen keyboard, and opening and decoding what was picked.
 *
 * The library calls the methods below from its own threads
 * (crates/app/src/platform/android.rs), so their names and types belong to
 * both sides.
 */
public final class MainActivity extends NativeActivity {
    private static final int PICK = 1;
    private static final int SAVE = 2;
    private static final int ASK = 2;
    private static final int ASK_QUIETLY = 3;

    private final Object lock = new Object();
    /** What was picked and not fetched yet: lines, or "!" and a problem. */
    private String picked;
    /** The file to be saved where the person says, and how that went. */
    private String toSave;
    private String saved;
    /** What was typed and not fetched yet. */
    private String typed;
    private Dialog typing;
    /** Whether the field above the keyboard is open or about to be. */
    private boolean isTyping;
    /** Whether a wide video fills the screen. */
    private boolean sideways;
    /** Whether the app can be seen. */
    private boolean seen;

    @Override
    protected void onCreate(Bundle state) {
        // The app keeps its own state in files; it always starts afresh.
        super.onCreate(null);
        turn();
    }

    @Override
    protected void onStart() {
        super.onStart();
        seen = true;
        ExportService.told(this);
    }

    @Override
    protected void onStop() {
        seen = false;
        super.onStop();
    }

    // ---- Which way up ----

    /** Turns phones sideways for a wide video that fills the screen, or back. */
    public void sideways(boolean on) {
        runOnUiThread(() -> {
            sideways = on;
            turn();
        });
    }

    /** Phones are held upright here. Tablets, and phones folded open, may be
     * held any way. */
    @SuppressLint("SourceLockedOrientationActivity")
    private void turn() {
        boolean big = getResources().getConfiguration().smallestScreenWidthDp >= 600;
        int wanted = big ? ActivityInfo.SCREEN_ORIENTATION_FULL_USER
                : sideways ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                : ActivityInfo.SCREEN_ORIENTATION_PORTRAIT;
        if (getRequestedOrientation() != wanted) {
            setRequestedOrientation(wanted);
        }
    }

    @Override
    public void onConfigurationChanged(Configuration now) {
        super.onConfigurationChanged(now);
        turn();
    }

    /** The library's window loop can run only once in a process, so the
     * process ends with the window and the next start is a fresh one. Every
     * finished edit is already saved. */
    @SuppressLint("MissingSuperCall")
    @Override
    protected void onDestroy() {
        Process.killProcess(Process.myPid());
    }

    // ---- Picking media ----

    /** What each kind of files can be called by the apps that have them. */
    private static final String[][] KINDS = {
        {"video/*", "image/*"},
        {"audio/*", "application/ogg", "video/*"},
        {"font/*", "application/x-font-ttf", "application/x-font-otf", "application/x-font-truetype",
            "application/font-sfnt", "application/vnd.ms-opentype", "application/octet-stream"},
        {"application/x-subrip", "application/x-srt", "text/*", "application/octet-stream"},
        // Their own kind is known to nobody, and some apps look inside.
        {"*/*"},
    };

    /** Opens the system's picker: for videos and photos (0), sounds (1),
     * fonts (2), subtitles (3) or whole projects (4). */
    @SuppressLint("NewApi") // hasPhotoPicker() checks.
    public void pick(int kind, boolean many) {
        runOnUiThread(() -> {
            if (kind == 0 && hasPhotoPicker()) {
                Intent photos = new Intent(MediaStore.ACTION_PICK_IMAGES);
                if (many) {
                    photos.putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, Math.min(100, MediaStore.getPickImagesMaxLimit()));
                    // Number them in the order they are tapped, where the
                    // system can (Android 15 and updated older ones).
                    photos.putExtra("android.provider.extra.PICK_IMAGES_IN_ORDER", true);
                }
                if (open(photos)) {
                    return;
                }
            }
            Intent files = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            files.addCategory(Intent.CATEGORY_OPENABLE);
            files.setType("*/*");
            files.putExtra(Intent.EXTRA_MIME_TYPES, KINDS[kind]);
            files.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, many);
            if (!open(files)) {
                answer("!This phone has no app for picking files");
            }
        });
    }

    private static boolean hasPhotoPicker() {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                || (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                        && SdkExtensions.getExtensionVersion(Build.VERSION_CODES.R) >= 2);
    }

    @SuppressWarnings("deprecation")
    private boolean open(Intent intent) {
        try {
            startActivityForResult(intent, PICK);
            return true;
        } catch (ActivityNotFoundException e) {
            return false;
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request == SAVE) {
            save(result == RESULT_OK && data != null ? data.getData() : null);
            return;
        }
        if (request != PICK) {
            return;
        }
        List<Uri> found = new ArrayList<>();
        if (result == RESULT_OK && data != null) {
            ClipData several = data.getClipData();
            if (several != null) {
                for (int i = 0; i < several.getItemCount(); i++) {
                    found.add(several.getItemAt(i).getUri());
                }
            } else if (data.getData() != null) {
                found.add(data.getData());
            }
        }
        // Asking for names can take a moment for files that live online.
        new Thread(() -> {
            StringBuilder lines = new StringBuilder();
            for (Uri uri : found) {
                if (uri == null) {
                    continue;
                }
                try {
                    // Keeps working after the app or the phone restarts.
                    getContentResolver().takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
                } catch (SecurityException e) {
                    // Some file apps only lend a file until the app closes.
                }
                lines.append(uri).append('#').append(name(uri)).append('\n');
            }
            answer(lines.toString());
        }).start();
    }

    /** Asks where a file of the app should go, and puts it there. Without a
     * file, only tells the place, for createFile(). */
    @SuppressWarnings("deprecation")
    public void saveFile(String from, String name, String type) {
        runOnUiThread(() -> {
            toSave = from;
            Intent where = new Intent(Intent.ACTION_CREATE_DOCUMENT);
            where.addCategory(Intent.CATEGORY_OPENABLE);
            where.setType(type);
            where.putExtra(Intent.EXTRA_TITLE, name);
            try {
                startActivityForResult(where, SAVE);
            } catch (ActivityNotFoundException e) {
                told("!This phone has no app for saving files");
            }
        });
    }

    private void save(Uri to) {
        String from = toSave;
        toSave = null;
        if (to == null || from == null) {
            told("");
            return;
        }
        if (from.isEmpty()) {
            told(to.toString());
            return;
        }
        new Thread(() -> {
            try (java.io.InputStream in = new java.io.FileInputStream(from);
                    java.io.OutputStream out = getContentResolver().openOutputStream(to, "wt")) {
                byte[] part = new byte[1 << 16];
                for (int n = in.read(part); n > 0; n = in.read(part)) {
                    out.write(part, 0, n);
                }
                told("Saved");
            } catch (Exception e) {
                told("!It could not be saved: " + e.getMessage());
            }
        }).start();
    }

    private void told(String text) {
        synchronized (lock) {
            saved = text;
        }
    }

    /** How saving went, once: null for not yet, empty when nobody wanted it
     * after all, "!" and a problem, or something else when it is done. */
    public String takeSaved() {
        synchronized (lock) {
            String answer = saved;
            saved = null;
            return answer;
        }
    }

    private void answer(String text) {
        synchronized (lock) {
            picked = text;
        }
    }

    /** What was picked since the last call: null for nothing yet, empty when
     * the picker was closed, otherwise one "uri#name.ext" a line. */
    public String takePicked() {
        synchronized (lock) {
            String answer = picked;
            picked = null;
            return answer;
        }
    }

    /** The file's name, always with an ending that says what it is. */
    private String name(Uri uri) {
        String name = null;
        try (Cursor c = getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                name = c.getString(0);
            }
        } catch (RuntimeException e) {
            // Then it goes without its name.
        }
        String type = getContentResolver().getType(uri);
        name = name == null ? "" : name.replaceAll("[/\\\\\\r\\n#]", " ").trim();
        int dot = name.lastIndexOf('.');
        String ending = dot < 0 ? "" : name.substring(dot + 1).toLowerCase(Locale.ROOT);
        String known = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ending);
        String kind = type == null ? "" : type.substring(0, type.indexOf('/') + 1);
        if (known == null || !(type == null || known.startsWith(kind) || type.equals("application/ogg"))) {
            String right = MimeTypeMap.getSingleton().getExtensionFromMimeType(type);
            if (right == null) {
                right = kind.equals("video/") ? "mp4" : kind.equals("audio/") ? "m4a" : "jpg";
            }
            name = (name.isEmpty() ? "Picked" : name) + "." + right;
        }
        return name;
    }

    // ---- Files ----

    /** A file descriptor for a content URI, for the caller to close; -1 when
     * it cannot be opened. */
    public int openFile(String uri) {
        try {
            ParcelFileDescriptor file = getContentResolver().openFileDescriptor(Uri.parse(uri), "r");
            return file == null ? -1 : file.detachFd();
        } catch (Exception e) {
            return -1;
        }
    }

    /** The languages chosen for this app or, without that, for the phone,
     * the first choice first, with commas between them. The library's own
     * copy of the settings misses it when the app's language changes. */
    public String languages() {
        return getResources().getConfiguration().getLocales().toLanguageTags();
    }

    /** The size of texts chosen in the phone's settings; 1 is the usual. */
    public float textScale() {
        return getResources().getConfiguration().fontScale;
    }

    /** The phone's voices, as Voices.list() tells them. Waits. */
    public String voices() throws InterruptedException {
        return Voices.list(this);
    }

    /** Reads a text aloud into a sound file. Waits until it is done. */
    public boolean readAloud(String text, String voice, float rate, String file) throws InterruptedException {
        return Voices.read(this, text, voice, rate, file);
    }

    /** The system's settings for its voices. */
    public void moreVoices() {
        startActivity(new Intent("com.android.settings.TTS_SETTINGS"));
    }

    /** The language chosen in the app, which may be another than the phone's. */
    public void speak(String language) {
        Words.language = language;
    }

    /** The file createFile() began. Whoever keeps it (an app for files in the
     * cloud, perhaps) waits for this to be closed before it looks inside. */
    private volatile ParcelFileDescriptor writing;

    /** A file descriptor for writing a new file at a place the user chose,
     * for the caller to close, and then to call finishFile(); -1 when that
     * cannot be done. */
    public int createFile(String uri) {
        try {
            ParcelFileDescriptor file = getContentResolver().openFileDescriptor(Uri.parse(uri), "wt");
            if (file == null) {
                return -1;
            }
            writing = file;
            return ParcelFileDescriptor.dup(file.getFileDescriptor()).detachFd();
        } catch (Exception e) {
            return -1;
        }
    }

    /** All of the file is written. Returns whether it arrived. */
    public boolean finishFile() {
        ParcelFileDescriptor file = writing;
        writing = null;
        try {
            if (file != null) {
                file.close();
            }
            return true;
        } catch (Exception e) {
            return false;
        }
    }

    /** Deletes a file that createFile() began and nobody finished. */
    public void discardFile(String uri) {
        ParcelFileDescriptor file = writing;
        writing = null;
        try {
            if (file != null) {
                file.closeWithError("not finished");
            }
        } catch (Exception e) {
            // It is deleted in any case.
        }
        try {
            android.provider.DocumentsContract.deleteDocument(getContentResolver(), Uri.parse(uri));
        } catch (Exception e) {
            // Then it stays, incomplete.
        }
    }

    /** Decodes a photo upright, at most the given size. The photo's width and
     * height, the picture's width and height, then its pixels. */
    public int[] decodePhoto(String file, int maxWidth, int maxHeight) throws java.io.IOException {
        ImageDecoder.Source source = file.startsWith("content:")
                ? ImageDecoder.createSource(getContentResolver(), Uri.parse(file))
                : ImageDecoder.createSource(new File(file));
        int[] full = new int[2];
        Bitmap picture = ImageDecoder.decodeBitmap(source, (decoder, info, from) -> {
            full[0] = info.getSize().getWidth();
            full[1] = info.getSize().getHeight();
            float scale = Math.min(1f, Math.min(maxWidth / (float) full[0], maxHeight / (float) full[1]));
            decoder.setTargetSize(Math.max(1, Math.round(full[0] * scale)), Math.max(1, Math.round(full[1] * scale)));
            decoder.setAllocator(ImageDecoder.ALLOCATOR_SOFTWARE);
            decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB));
        });
        int w = picture.getWidth();
        int h = picture.getHeight();
        int[] out = new int[4 + w * h];
        out[0] = full[0];
        out[1] = full[1];
        out[2] = w;
        out[3] = h;
        picture.getPixels(out, 4, w, 0, 0, w, h);
        picture.recycle();
        return out;
    }

    /** An emoji as a square picture, or null if the phone has none for it. */
    public int[] drawEmoji(String what, int size) {
        Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        if (size < 1 || size > 2048 || !paint.hasGlyph(what)) {
            return null;
        }
        paint.setTextSize(size * 0.8f);
        float width = paint.measureText(what);
        Paint.FontMetrics m = paint.getFontMetrics();
        float scale = Math.min(1f, size / Math.max(width, m.descent - m.ascent));
        paint.setTextSize(size * 0.8f * scale);
        paint.setTextAlign(Paint.Align.CENTER);
        paint.getFontMetrics(m);
        Bitmap picture = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
        new Canvas(picture).drawText(what, size / 2f, (size - m.ascent - m.descent) / 2f, paint);
        int[] out = new int[size * size];
        picture.getPixels(out, 0, size, 0, 0, size, size);
        picture.recycle();
        return out;
    }

    // ---- Typing ----

    /** Opens a field above the keyboard for a piece of text. Every change can
     * be fetched with {@link #takeTyped}. */
    public void editText(String text, String hint, boolean manyLines, boolean selectAll) {
        synchronized (lock) {
            isTyping = true;
        }
        runOnUiThread(() -> {
            Dialog before = typing;
            typing = null;
            if (before != null) {
                before.dismiss();
            }
            synchronized (lock) {
                typed = null;
            }
            Dialog dialog = new Dialog(this, R.style.Typing);
            dialog.setContentView(R.layout.typing);
            dialog.setCanceledOnTouchOutside(true);
            EditText field = dialog.findViewById(R.id.field);
            Button done = dialog.findViewById(R.id.done);
            done.setText(Words.of(this, R.string.done));
            int lines = manyLines ? InputType.TYPE_TEXT_FLAG_MULTI_LINE : 0;
            field.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES | lines);
            field.setMaxLines(manyLines ? 4 : 1);
            field.setImeOptions(EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
            field.setHint(hint);
            field.setText(text);
            if (selectAll) {
                field.selectAll();
            } else {
                field.setSelection(field.length());
            }
            field.addTextChangedListener(new TextWatcher() {
                @Override
                public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

                @Override
                public void onTextChanged(CharSequence s, int start, int before, int count) {}

                @Override
                public void afterTextChanged(Editable now) {
                    synchronized (lock) {
                        typed = now.toString();
                    }
                }
            });
            field.setOnEditorActionListener((view, action, event) -> {
                if (action == EditorInfo.IME_ACTION_DONE) {
                    dialog.dismiss();
                    return true;
                }
                return false;
            });
            done.setOnClickListener(view -> dialog.dismiss());
            dialog.setOnDismissListener(d -> {
                if (typing == dialog) {
                    typing = null;
                    synchronized (lock) {
                        isTyping = false;
                    }
                }
            });
            Window window = dialog.getWindow();
            window.setGravity(Gravity.BOTTOM);
            window.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE
                    | WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
            typing = dialog;
            dialog.show();
            field.requestFocus();
            field.postDelayed(() -> {
                InputMethodManager keyboard = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                keyboard.showSoftInput(field, 0);
            }, 80);
        });
    }

    /** The text as it is now if it changed since the last call, else null. */
    public String takeTyped() {
        synchronized (lock) {
            String now = typed;
            typed = null;
            return now;
        }
    }

    /** Whether the field is still open. */
    public boolean isTyping() {
        synchronized (lock) {
            return isTyping;
        }
    }

    // ---- Exporting ----

    /** An export starts: from now on it goes on behind other apps too. */
    @SuppressLint("InlinedApi") // Older versions never ask.
    public void exportBegins() {
        runOnUiThread(() -> {
            ExportService.begin(this);
            // It works without, only unseen. So this asks once and leaves it
            // at that: after a "no" Android wants the question explained.
            String notes = Manifest.permission.POST_NOTIFICATIONS;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                    && checkSelfPermission(notes) != PackageManager.PERMISSION_GRANTED
                    && !shouldShowRequestPermissionRationale(notes)) {
                requestPermissions(new String[] {notes}, ASK_QUIETLY);
            }
        });
    }

    /** Shows how far the export is, in percent. Returns whether it was
     * cancelled in the notification. */
    public boolean exportGoesOn(int percent) {
        runOnUiThread(() -> ExportService.progress(percent));
        return ExportService.stopped;
    }

    /** The export is over. The title is shown to someone in another app; it
     * is null when there is nothing to say. */
    public void exportEnds(String title) {
        runOnUiThread(() -> {
            ExportService.end();
            if (title != null && !seen) {
                ExportService.tell(this, title);
            }
        });
    }

    // ---- Small things ----

    /** A light tap felt in the hand. */
    public void haptic() {
        runOnUiThread(() -> {
            View view = getWindow().getDecorView();
            view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
        });
    }

    /** Keeps the screen on, or lets it turn off again. */
    public void keepAwake(boolean on) {
        runOnUiThread(() -> {
            if (on) {
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            } else {
                getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            }
        });
    }

    /** Puts the app away without ending it. */
    public void leave() {
        runOnUiThread(() -> moveTaskToBack(true));
    }

    /** Whether files may be written to the gallery. Only Android 9 has to ask
     * for that; this shows its question. */
    public boolean maySave() {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q || may(Manifest.permission.WRITE_EXTERNAL_STORAGE);
    }

    /** Whether the microphone may be used, for speaking over a video. */
    public boolean mayRecord() {
        return may(Manifest.permission.RECORD_AUDIO);
    }

    private boolean may(String permission) {
        if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        runOnUiThread(() -> requestPermissions(new String[] {permission}, ASK));
        return false;
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);
        // After two refusals Android stops asking and refuses at once; then
        // only the settings can change it.
        if (request == ASK && results.length > 0 && results[0] != PackageManager.PERMISSION_GRANTED
                && !shouldShowRequestPermissionRationale(permissions[0])) {
            Intent settings = new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", getPackageName(), null));
            try {
                startActivity(settings);
            } catch (ActivityNotFoundException e) {
                // Nothing more to offer.
            }
        }
    }
}
