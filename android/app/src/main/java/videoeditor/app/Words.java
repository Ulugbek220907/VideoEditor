package videoeditor.app;

import android.content.Context;
import android.content.res.Configuration;
import java.util.Locale;

/** The few words that the system shows for the app, in the app's language. */
final class Words {
    static volatile String language = "";

    private Words() {}

    static Locale locale() {
        return language.isEmpty() ? Locale.getDefault() : Locale.forLanguageTag(language);
    }

    static String of(Context context, int id) {
        if (language.isEmpty()) {
            return context.getString(id);
        }
        Configuration own = new Configuration(context.getResources().getConfiguration());
        own.setLocale(Locale.forLanguageTag(language));
        return context.createConfigurationContext(own).getString(id);
    }
}
