package videoeditor.app;

import android.content.Context;
import android.os.Bundle;
import android.speech.tts.TextToSpeech;
import android.speech.tts.UtteranceProgressListener;
import android.speech.tts.Voice;
import java.io.File;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * Reads texts aloud into sound files, with the voices that are on the phone.
 * Voices that would send the text to a server are left out. Everything here
 * waits: it is not for the main thread.
 */
final class Voices {
    private static TextToSpeech engine;

    private Voices() {}

    /** The phone's reader, or null when it has none. */
    private static TextToSpeech engine(Context context) throws InterruptedException {
        if (engine != null) {
            return engine;
        }
        CountDownLatch done = new CountDownLatch(1);
        int[] how = {TextToSpeech.ERROR};
        TextToSpeech made = new TextToSpeech(context.getApplicationContext(), status -> {
            how[0] = status;
            done.countDown();
        });
        if (!done.await(10, TimeUnit.SECONDS) || how[0] != TextToSpeech.SUCCESS) {
            made.shutdown();
            return null;
        }
        engine = made;
        return made;
    }

    /** A voice in each line: its name, its language's tag and that language's
     * name, with tabs between them. */
    static synchronized String list(Context context) throws InterruptedException {
        TextToSpeech reader = engine(context);
        Set<Voice> all = reader == null ? null : reader.getVoices();
        StringBuilder out = new StringBuilder();
        if (all == null) {
            return "";
        }
        Locale shown = Words.locale();
        for (Voice voice : all) {
            Set<String> features = voice.getFeatures();
            boolean here = features == null || !features.contains(TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED);
            Locale locale = voice.getLocale();
            if (here && !voice.isNetworkConnectionRequired() && locale != null) {
                out.append(voice.getName()).append('\t').append(locale.toLanguageTag()).append('\t')
                        .append(locale.getDisplayLanguage(shown)).append('\n');
            }
        }
        return out.toString();
    }

    /** Whether the text is in the file now, as speech. */
    static synchronized boolean read(Context context, String text, String name, float rate, String file) throws InterruptedException {
        TextToSpeech reader = engine(context);
        if (reader == null) {
            return false;
        }
        Set<Voice> all = reader.getVoices();
        if (all != null) {
            for (Voice voice : all) {
                if (voice.getName().equals(name)) {
                    reader.setVoice(voice);
                }
            }
        }
        reader.setSpeechRate(rate);
        CountDownLatch done = new CountDownLatch(1);
        boolean[] good = {false};
        reader.setOnUtteranceProgressListener(new UtteranceProgressListener() {
            @Override
            public void onStart(String id) {}

            @Override
            public void onDone(String id) {
                good[0] = true;
                done.countDown();
            }

            @Override
            public void onError(String id) {
                done.countDown();
            }
        });
        if (reader.synthesizeToFile(text, new Bundle(), new File(file), "read") != TextToSpeech.SUCCESS) {
            // It may have been closed by the system meanwhile.
            reader.shutdown();
            engine = null;
            return false;
        }
        if (!done.await(90, TimeUnit.SECONDS)) {
            reader.stop();
        }
        return good[0];
    }
}
