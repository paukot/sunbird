use phoenix_runtime::{
   Decoration,
   MountSlot,
};
use plugin_harness::{
   App,
   Draft,
   Event,
   Host,
   Message,
   scenario,
};
use serde::Serialize;

const TRANSLATE: &str = "https://translate-pa.googleapis.com/v1/translate";
const LANGUAGES: &str = "https://translate-pa.googleapis.com/v1/supportedLanguages";
const KAGI: &str = "https://translate.kagi.com/api/translate";

/// Google's answer to a translation.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Translated {
   translation:     &'static str,
   source_language: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Languages {
   source_languages: [Language; 2],
}

#[derive(Serialize)]
struct Language {
   language: &'static str,
   name:     &'static str,
}

fn google(app: &App, translation: &'static str, source_language: &'static str) {
   app.web(TRANSLATE, 200, &Translated {
      translation,
      source_language,
   });
   language_names(app);
}

fn language_names(app: &App) {
   app.web(LANGUAGES, 200, &Languages {
      source_languages: [
         Language {
            language: "es",
            name:     "Spanish",
         },
         Language {
            language: "en",
            name:     "English",
         },
      ],
   });
}

/// Google answering only a request for `from` into `to`.
fn google_between(app: &App, from: &str, to: &str, translation: &'static str) {
   let url = format!(
      "{TRANSLATE}?params.client=gtx&dataTypes=TRANSLATION&\
       key=AIzaSyDLEeFI5OtFBwYBIoK_jj5m32rZK5CkCXA&query.sourceLanguage={from}&query.\
       targetLanguage={to}&"
   );
   app.web(&url, 200, &Translated {
      translation,
      source_language: "es",
   });
   language_names(app);
}

const fn desktop(app: &App) -> bool {
   matches!(app.host(), Host::Linux | Host::Macos | Host::Windows)
}

/// Kagi's answer to a translation.
#[derive(Serialize)]
struct KagiTranslated {
   translation:       &'static str,
   detected_language: Detected,
}

#[derive(Serialize)]
struct Detected {
   iso:   &'static str,
   label: &'static str,
}

fn kagi(app: &App, status: u16) {
   app.setting("service").pick("kagi");
   app.setting("kagiToken").text("synthetic-token");
   app.web(KAGI, status, &KagiTranslated {
      translation:       "hi there",
      detected_language: Detected {
         iso:   "es",
         label: "Español",
      },
   });
}

fn under(app: &App, message: u64) -> Vec<String> {
   let lines = app
      .decorations(Decoration::MessageContent, message)
      .iter()
      .map(|drawn| drawn.text())
      .collect::<Vec<_>>();
   // A desktop note reads as the phones' line: the text, then the language in
   // brackets.
   let notes = app
      .decorations(Decoration::MessageContentNote, message)
      .iter()
      .map(|drawn| {
         let [text, from] = &drawn.pieces[..] else {
            panic!("a note is its text and where it was from");
         };
         let language = from
            .text
            .strip_prefix("(translated from ")
            .and_then(|from| from.strip_suffix(" - "))
            .expect("the note says where it was from");
         format!("{} ({language})", text.text)
      })
      .collect::<Vec<_>>();
   lines.into_iter().chain(notes).collect()
}

scenario!(shows_only_on_a_message_with_text, |app| {
   let row = app.action();
   assert!(row.shown_on(&Message::new(900).saying("hola")));
   assert!(!row.shown_on(&Message::new(901)));
});

scenario!(draws_the_translation_under_the_message, |app| {
   google(app, "hello", "es");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), ["hello (Spanish)"]);
});

scenario!(says_when_the_message_is_in_the_target_language, |app| {
   google(app, "hello", "en");

   app.action().press(&Message::new(900).saying("hello"));

   assert_eq!(under(app, 900), ["Already in English"]);
});

scenario!(says_when_google_fails, |app| {
   app.web(TRANSLATE, 500, &());

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), ["Translation failed: Google answered 500"]);
});

scenario!(says_already_in_a_regional_variant_of_the_target, |app| {
   google(app, "¡hola!", "es-419");
   app.setting("target").text("es");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), ["Already in Spanish"]);
});

scenario!(translates_new_messages_in_listed_channels, |app| {
   google(app, "hello", "es");
   app.setting("channels").text("5, 6");

   app.gateway(
      Event::MessageCreate,
      &Message::new(900).in_channel(6).saying("hola"),
   );
   app.gateway(
      Event::MessageCreate,
      &Message::new(901).in_channel(7).saying("hola"),
   );

   assert_eq!(under(app, 900), ["hello (Spanish)"]);
   assert_eq!(under(app, 901), Vec::<String>::new());
});

scenario!(stays_quiet_when_a_listed_channel_fails, |app| {
   app.web(TRANSLATE, 500, &());
   app.setting("channels").text("6");

   app.gateway(
      Event::MessageCreate,
      &Message::new(900).in_channel(6).saying("hola"),
   );

   assert_eq!(under(app, 900), Vec::<String>::new());
});

scenario!(translates_through_kagi_with_a_token, |app| {
   kagi(app, 200);

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), ["hi there (Español)"]);
});

scenario!(says_when_kagi_rejects_the_token, |app| {
   kagi(app, 401);

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), [
      "Translation failed: Kagi rejected the session token"
   ]);
});

scenario!(uses_google_once_kagi_runs_out_of_quota, |app| {
   kagi(app, 429);
   google(app, "hello", "es");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), ["hello (Spanish)"]);
});

scenario!(uses_google_for_kagi_without_a_token, |app| {
   app.setting("service").pick("kagi");
   google(app, "hello", "es");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), ["hello (Spanish)"]);
});

scenario!(opens_the_language_dialog_from_the_chat_bar, |app| {
   if !desktop(app) {
      return;
   }
   let button = app.button(MountSlot::ComposerActions);
   assert_eq!(button.label(), "Open Translate Modal");

   button.press();

   let page = app.page();
   assert_eq!(page.title(), "Translate");
   assert_eq!(page.selected(), [
      Some("auto"),
      Some("en"),
      Some("auto"),
      Some("en")
   ]);
   assert_eq!(page.values(0)[0], "auto");
   assert!(!page.values(1).contains(&"auto"));
   assert_eq!(page.values(2)[0], "auto");
   assert!(!page.values(3).contains(&"auto"));
   assert_eq!(page.switches(), [("Auto Translate", false)]);
   page.dismiss();
   assert!(!app.has_page());
});

scenario!(
   translates_between_the_languages_picked_in_the_dialog,
   |app| {
      if !desktop(app) {
         return;
      }
      app.button(MountSlot::ComposerActions).press();
      app.page().select(0, "es");
      app.page().select(1, "de");
      google_between(app, "es", "de", "hallo");

      app.action().press(&Message::new(900).saying("hola"));

      assert_eq!(under(app, 900), ["hallo (Spanish)"]);
   }
);

scenario!(lets_the_target_setting_replace_a_pick, |app| {
   if !desktop(app) {
      return;
   }
   app.button(MountSlot::ComposerActions).press();
   app.page().select(1, "de");
   app.page().dismiss();

   app.setting("target").text("fr");
   app.button(MountSlot::ComposerActions).press();

   assert_eq!(app.page().selected()[..2], [Some("auto"), Some("fr")]);
});

scenario!(forgets_the_picks_when_the_service_changes, |app| {
   if !desktop(app) {
      return;
   }
   app.button(MountSlot::ComposerActions).press();
   app.page().select(0, "es");
   app.page().select(2, "fr");
   app.page().dismiss();

   app.setting("service").pick("kagi");
   app.button(MountSlot::ComposerActions).press();

   assert_eq!(app.page().selected(), [
      Some("auto"),
      Some("en"),
      Some("auto"),
      Some("en")
   ]);
   assert_eq!(app.page().values(0).len(), 276);
});

scenario!(hides_the_chat_bar_button_with_its_setting, |app| {
   if !desktop(app) {
      assert!(!app.has_button(MountSlot::ComposerActions));
      return;
   }
   assert!(app.has_button(MountSlot::ComposerActions));

   app.setting("showButton").switch(false);
   assert!(!app.has_button(MountSlot::ComposerActions));

   app.setting("showButton").switch(true);
   assert!(app.has_button(MountSlot::ComposerActions));
});

fn sent(app: &App, text: &str) -> String {
   app.post(Draft::new(text))
      .expect("the message is sent")
      .content()
      .to_owned()
}

scenario!(sends_messages_as_typed_until_auto_translate_is_on, |app| {
   google(app, "hello", "es");

   assert_eq!(sent(app, "hola"), "hola");
   assert_eq!(app.toasts(), Vec::<String>::new());
});

scenario!(translates_what_is_sent, |app| {
   if !desktop(app) {
      return;
   }
   google_between(app, "es", "fr", "salut");
   app.button(MountSlot::ComposerActions).press();
   app.page().select(2, "es");
   app.page().select(3, "fr");
   app.page().switch(0, true);

   assert_eq!(sent(app, "hola"), "salut");
   assert_eq!(app.toasts(), Vec::<String>::new());
   assert!(app.button(MountSlot::ComposerActions).active());
});

scenario!(translates_what_is_sent_once_the_setting_is_on, |app| {
   if !desktop(app) {
      return;
   }
   google_between(app, "auto", "en", "hello");

   app.setting("autoTranslate").switch(true);

   assert_eq!(sent(app, "hola"), "hello");
   assert_eq!(app.toasts(), Vec::<String>::new());
   assert!(app.button(MountSlot::ComposerActions).active());
});

scenario!(sends_the_original_when_translating_fails, |app| {
   if !desktop(app) {
      return;
   }
   app.web(TRANSLATE, 500, &());
   app.setting("autoTranslate").switch(true);

   assert_eq!(sent(app, "hola"), "hola");
   assert_eq!(app.toasts(), ["Translation failed: Google answered 500"]);
});

scenario!(toggles_auto_translate_from_the_chat_bar, |app| {
   if !desktop(app) {
      return;
   }
   google_between(app, "auto", "en", "hello");
   let button = || app.button(MountSlot::ComposerActions);

   button().alternate_press();
   assert!(button().active());
   assert_eq!(app.page().buttons(), ["Got it", "Disable Auto-Translate"]);
   app.page().press(1);
   assert!(!app.has_page());
   assert!(!button().active());
   assert_eq!(sent(app, "hola"), "hola");

   button().alternate_press();
   app.page().switch(0, true);
   app.page().press(0);
   assert_eq!(sent(app, "hola"), "hello");

   button().alternate_press();
   button().alternate_press();
   assert!(button().active());
   assert!(!app.has_page());
});

scenario!(leaves_sending_alone_on_phones, |app| {
   if desktop(app) {
      return;
   }
   google(app, "hello", "es");

   app.setting("autoTranslate").switch(true);

   assert_eq!(sent(app, "hola"), "hola");
});

scenario!(draws_a_translation_as_a_note_with_a_link, |app| {
   if !desktop(app) {
      return;
   }
   google(app, "hello", "es");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(app.decorations(Decoration::MessageContent, 900).len(), 0);
   let note = &app.decorations(Decoration::MessageContentNote, 900)[0];
   assert_eq!(note.pieces[0].text, "hello");
   assert_eq!(note.pieces[0].icons.len(), 1);
   let link = note.link.as_ref().expect("a note has a link");
   assert_eq!((link.label.as_str(), link.after.as_str()), ("Dismiss", ")"));
});

scenario!(dismisses_a_translation_with_its_link, |app| {
   if !desktop(app) {
      return;
   }
   google(app, "hello", "es");
   app.action().press(&Message::new(900).saying("hola"));
   app.action().press(&Message::new(901).saying("hola"));

   let note = &app.decorations(Decoration::MessageContentNote, 900)[0];
   app.press_link(note.link.as_ref().expect("a note has a link"), 900);

   assert_eq!(under(app, 900), Vec::<String>::new());
   assert_eq!(under(app, 901), ["hello (Spanish)"]);
});

scenario!(keeps_a_status_line_plain_on_desktop, |app| {
   if !desktop(app) {
      return;
   }
   google(app, "hello", "en");

   app.action().press(&Message::new(900).saying("hello"));

   assert_eq!(
      app.decorations(Decoration::MessageContentNote, 900).len(),
      0
   );
   assert_eq!(under(app, 900), ["Already in English"]);
});
