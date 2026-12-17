use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::running_on,
   http::{
      Method as HttpMethod,
      Request as HttpRequest,
      fetch,
   },
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send_later,
   },
   settings::{
      self,
      Value,
   },
   storage,
   types::{
      Icon,
      Place,
      Platform,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Checkbox,
      Choice as UiChoice,
      Component,
      Decorator,
      Dialog,
      DialogSize,
      Glyph,
      GlyphArt,
      MessageAction,
      Mounted,
      Node,
      Piece,
      Rendered,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      add_message_action,
      decorate,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
   Slot,
};

mod languages;

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Service {
   #[choice(value = "google", label = "Google Translate")]
   Google,
   #[choice(value = "kagi", label = "Kagi, standard quality")]
   Kagi,
   #[choice(
      value = "kagi-best",
      label = "Kagi, best quality (about 10x the usage)"
   )]
   KagiBest,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "channels",
      title = "Channels",
      description = "Channel IDs to translate, separated by commas",
      default = ""
   )]
   channels:       String,
   #[setting(
      key = "target",
      title = "Target language",
      description = "Language code to translate into, like en or de, until one is picked in the \
                     Translate dialog",
      default = "en"
   )]
   target:         String,
   #[setting(key = "service", title = "Service", default = Service::Google)]
   service:        Service,
   #[setting(
      key = "kagiToken",
      title = "Kagi session token",
      description = "The token from the Session Link in kagi.com/settings/user_details",
      default = "",
      secret
   )]
   kagi_token:     String,
   #[setting(
      key = "showButton",
      title = "Show the chat bar button",
      description = "A button beside the message box that opens the Translate dialog",
      default = true
   )]
   show_button:    bool,
   #[setting(
      key = "autoTranslate",
      title = "Auto Translate",
      description = "Automatically translate your messages before sending. You can also \
                     Shift+click or right-click the translate button to toggle this. Desktop only",
      default = false
   )]
   auto_translate: bool,
}

const GOOGLE_KEY: &str = "AIzaSyDLEeFI5OtFBwYBIoK_jj5m32rZK5CkCXA";
const MAX_NOTES: usize = 512;

#[derive(sunbird_sdk::FromJson)]
struct SupportedLanguages {
   #[json(rename = "sourceLanguages", default)]
   source_languages: Vec<SourceLanguage>,
}

#[derive(sunbird_sdk::FromJson)]
struct SourceLanguage {
   language: String,
   name:     String,
}

#[derive(sunbird_sdk::FromJson)]
struct GoogleResponse {
   translation:     String,
   #[json(rename = "sourceLanguage")]
   source_language: String,
}

#[derive(sunbird_sdk::FromJson)]
struct KagiResponse {
   translation:       String,
   #[json(rename = "detected_language")]
   detected_language: Option<KagiLanguage>,
}

#[derive(sunbird_sdk::FromJson)]
struct KagiLanguage {
   iso:   String,
   label: String,
}

#[derive(sunbird_sdk::ToJson)]
struct KagiBody {
   text:            String,
   #[json(rename = "source_lang")]
   source_lang:     String,
   #[json(rename = "target_lang")]
   target_lang:     String,
   #[json(rename = "skip_definition")]
   skip_definition: bool,
   model:           String,
}

struct Translation {
   text:  String,
   from:  String,
   label: String,
}

thread_local! {
   static NOTES: RefCell<Vec<(u64, Shown)>> = const { RefCell::new(Vec::new()) };
   static LANGUAGE_NAMES: RefCell<Option<HashMap<String, String>>> = const { RefCell::new(None) };
   static DECORATOR: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static NOTE: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static HOOKS: RefCell<Option<Subscription>> = const { RefCell::new(None) };
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static BUTTON: RefCell<Option<ChatButton>> = const { RefCell::new(None) };
   static SENDING: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static ALERT: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static DIALOG: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

/// Vencord's translate icon.
const ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 96 960 960"><path fill="#000" d="m475 976 181-480h82l186 480h-87l-41-126H604l-47 126h-82Zm151-196h142l-70-194h-2l-70 194Zm-466 76-55-55 204-204q-38-44-67.5-88.5T190 416h87q17 33 37.5 62.5T361 539q45-47 75-97.5T487 336H40v-80h280v-80h80v80h280v80H567q-22 69-58.5 135.5T419 598l98 99-30 81-127-122-200 200Z"/></svg>"##;

const BUTTON_TAG: u32 = 1;
const FROM_TAG: u32 = 2;
const TO_TAG: u32 = 3;
const DIALOG_TAG: u32 = 4;
const SENT_FROM_TAG: u32 = 5;
const SENT_TO_TAG: u32 = 6;
const AUTO_TAG: u32 = 7;
const ALTERNATE_TAG: u32 = 8;
const SEND_TAG: u32 = 9;
const ALERT_TAG: u32 = 10;
const DONT_SHOW_TAG: u32 = 11;
const GOT_IT_TAG: u32 = 12;
const DISABLE_TAG: u32 = 13;
const NOTE_TAG: u32 = 14;
const AUTO_HELP: &str = "Automatically translate your messages before sending. You can also \
                         Shift+click or right-click the translate button to toggle this";
const DISMISSED_ALERT: &str = "dismissedAutoTranslateAlert";
/// Discord's `green-360`, the color of the button while Auto Translate is on.
const ON_FILL: &str = "#23a55a";

/// What is drawn under a message.
struct Shown {
   text:  String,
   /// The language a translation was from, or nothing for a plain line.
   label: Option<String>,
}

struct ChatButton {
   node:     Node,
   _mounted: Mounted,
}

/// A language the dialog picks. What it picked is kept in storage, and without
/// one the settings page decides the language incoming messages go to.
#[derive(Clone, Copy)]
enum Language {
   From,
   To,
   SentFrom,
   SentTo,
}

impl Language {
   const ALL: [Self; 4] = [Self::From, Self::To, Self::SentFrom, Self::SentTo];

   const fn key(self) -> &'static str {
      match self {
         Self::From => "receivedInput",
         Self::To => "receivedOutput",
         Self::SentFrom => "sentInput",
         Self::SentTo => "sentOutput",
      }
   }

   /// Whether it names what is translated from, which can be detected.
   const fn is_input(self) -> bool {
      matches!(self, Self::From | Self::SentFrom)
   }

   const fn title(self) -> &'static str {
      match self {
         Self::From => "Language incoming messages are translated from",
         Self::To => "Language incoming messages are translated to",
         Self::SentFrom => "Language your messages are translated from",
         Self::SentTo => "Language your messages are translated to",
      }
   }

   const fn tag(self) -> u32 {
      match self {
         Self::From => FROM_TAG,
         Self::To => TO_TAG,
         Self::SentFrom => SENT_FROM_TAG,
         Self::SentTo => SENT_TO_TAG,
      }
   }

   fn get(self, options: &Options) -> String {
      let picked = storage::get(self.key())
         .and_then(|json| sunbird::plugin::json::Value::parse(&json))
         .and_then(|value| value.text());
      picked.unwrap_or_else(|| {
         match self {
            Self::From | Self::SentFrom => "auto".to_owned(),
            Self::SentTo => "en".to_owned(),
            Self::To => {
               let target = options.target.trim();
               if target.is_empty() { "en" } else { target }.to_owned()
            },
         }
      })
   }

   /// `code` is one of the service's, which need no JSON escaping.
   fn set(self, code: &str) {
      if let Err(err) = storage::set(self.key(), &format!("\"{code}\"")) {
         write(
            Level::Warn,
            &format!("saving {}: {}", self.key(), err.name()),
         );
      }
   }

   /// Back to what the settings page says.
   fn forget(self) {
      storage::delete(self.key());
   }
}

const fn languages_of(service: Service) -> &'static [(&'static str, &'static str)] {
   match service {
      Service::Google => languages::GOOGLE,
      Service::Kagi | Service::KagiBest => languages::KAGI,
   }
}

fn desktop() -> bool {
   matches!(
      running_on(),
      Platform::Windows | Platform::Linux | Platform::Macos
   )
}

const fn stack(gap: Space) -> Stack {
   Stack {
      gap,
      align: Align::Stretch,
      wrap: false,
   }
}

/// A node of the dialog, which reports nothing but the dialog closing.
fn plain(component: &Component) -> Result<Node, String> {
   Ok(Node::create(DIALOG_TAG, component)?)
}

fn language_select(language: Language, options: &Options) -> Result<Node, String> {
   // Each table starts with detecting the language, which nothing can be
   // translated to.
   let entries = languages_of(options.service)
      .iter()
      .skip(usize::from(!language.is_input()))
      .map(|&(value, label)| {
         SelectEntry {
            value: value.to_owned(),
            label: label.to_owned(),
         }
      })
      .collect::<Vec<_>>();
   let selected = language.get(options);
   let selected = entries
      .iter()
      .any(|entry| entry.value == selected)
      .then_some(selected);
   let title = plain(&Component::Text(Text {
      value: language.title().to_owned(),
      style: TextStyle::Label,
      color: None,
   }))?;
   let section = plain(&Component::Column(stack(Space::Xs)))?;
   section.insert(&title, None);
   section.insert(
      &Node::create_select(language.tag(), &Select { entries, selected })?,
      None,
   );
   Ok(section)
}

fn open_dialog_for(options: &Options) -> Result<(), String> {
   let root = plain(&Component::Column(stack(Space::Md)))?;
   for language in Language::ALL {
      root.insert(&language_select(language, options)?, None);
   }
   root.insert(&plain(&Component::Divider)?, None);
   root.insert(
      &Node::create(
         AUTO_TAG,
         &Component::Toggle(Toggle {
            label: "Auto Translate".to_owned(),
            on:    options.auto_translate,
         }),
      )?,
      None,
   );
   root.insert(
      &plain(&Component::Text(Text {
         value: AUTO_HELP.to_owned(),
         style: TextStyle::Muted,
         color: None,
      }))?,
      None,
   );
   let dialog = open_dialog(
      &Dialog {
         title:    "Translate".to_owned(),
         subtitle: None,
         size:     DialogSize::Medium,
      },
      &root,
      None,
   )?;
   DIALOG.set(Some(dialog));
   Ok(())
}

/// The chat bar button, green while Auto Translate is on.
fn look(on: bool) -> Component {
   let icon = if on {
      ICON.replace("#000", ON_FILL)
   } else {
      ICON.to_owned()
   };
   Component::Button(Button {
      label:    "Open Translate Modal".to_owned(),
      icon:     Some(Icon::Svg(icon)),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

/// Puts the button beside the message box when the setting asks for it, and
/// takes it down when it doesn't.
fn follow_show_button(options: &Options) {
   if !options.show_button || !desktop() {
      BUTTON.set(None);
      return;
   }
   if BUTTON.with_borrow(Option::is_some) {
      return;
   }
   let mounted = Node::create(BUTTON_TAG, &look(options.auto_translate))
      .map_err(|err| err.name())
      .and_then(|node| {
         // Without a right or Shift click apart the button only opens the
         // dialog.
         if let Err(err) = node.set_alternate(ALTERNATE_TAG) {
            write(
               Level::Info,
               &format!("no right or Shift click: {}", err.name()),
            );
         }
         mount(Slot::ComposerActions.name(), &node)
            .map(|mounted| {
               ChatButton {
                  node,
                  _mounted: mounted,
               }
            })
            .map_err(|err| err.name())
      });
   match mounted {
      Ok(button) => BUTTON.set(Some(button)),
      Err(err) => write(Level::Info, &format!("no chat bar button: {err}")),
   }
}

fn warn_if_failed(opened: Result<(), String>) {
   if let Err(err) = opened {
      write(Level::Warn, &format!("opening a dialog: {err}"));
   }
}

/// Draws the button as Auto Translate is now, and holds sent messages only
/// while it is on.
fn follow_auto_translate(on: bool) {
   BUTTON.with_borrow(|button| {
      if let Some(button) = button {
         let _ = button.node.update(&look(on));
      }
   });
   SENDING.with_borrow_mut(|sending| {
      if !on {
         *sending = None;
      } else if sending.is_none() && desktop() {
         match hook_send_later(SEND_TAG) {
            Ok(hook) => *sending = Some(hook),
            Err(err) => write(Level::Warn, &format!("no auto translate: {}", err.name())),
         }
      }
   });
}

fn set_auto_translate(on: bool) {
   settings::set("autoTranslate", &Value::Switch(on));
   follow_auto_translate(on);
}

fn alert_dismissed() -> bool {
   storage::get(DISMISSED_ALERT).is_some_and(|saved| saved == "true")
}

/// Says what Auto Translate does, when the button turns it on.
fn open_alert() -> Result<(), String> {
   let dont_show = "Don't show this again".to_owned();
   let checked = alert_dismissed();
   let root = Node::create(ALERT_TAG, &Component::Column(stack(Space::Sm)))?;
   let checkbox = Checkbox {
      label: dont_show.clone(),
      checked,
   };
   let checkbox = Node::create_checkbox(DONT_SHOW_TAG, &checkbox).or_else(|_| {
      Node::create(
         DONT_SHOW_TAG,
         &Component::Toggle(Toggle {
            label: dont_show,
            on:    checked,
         }),
      )
   })?;
   root.insert(&checkbox, None);
   let footer = Node::create(ALERT_TAG, &Component::Row(stack(Space::Sm)))?;
   for (tag, label, style) in [
      (GOT_IT_TAG, "Got it", ButtonStyle::Secondary),
      (DISABLE_TAG, "Disable Auto-Translate", ButtonStyle::Primary),
   ] {
      let button = Component::Button(Button {
         label: label.to_owned(),
         icon: None,
         style,
         active: false,
         disabled: false,
      });
      footer.insert(&Node::create(tag, &button)?, None);
   }
   let dialog = open_dialog(
      &Dialog {
         title:    "Sunbird Auto-Translate Enabled".to_owned(),
         subtitle: Some(
            "You just enabled Auto Translate! Any message will automatically be translated before \
             being sent."
               .to_owned(),
         ),
         size:     DialogSize::Small,
      },
      &root,
      Some(&footer),
   )?;
   ALERT.set(Some(dialog));
   Ok(())
}

fn base_language(code: &str) -> String {
   code.split('-').next().unwrap_or(code).to_ascii_lowercase()
}

async fn language_names() -> HashMap<String, String> {
   if let Some(map) = LANGUAGE_NAMES.with_borrow(|map| map.clone()) {
      return map;
   }
   let response = fetch(HttpRequest {
      method:  HttpMethod::Get,
      url:     format!("https://translate-pa.googleapis.com/v1/supportedLanguages?client=gtx&display_language=en&key={GOOGLE_KEY}"),
      headers: vec![],
      body:    None,
   })
   .await;
   let Ok(response) = response else {
      return HashMap::new();
   };
   let body = String::from_utf8_lossy(&response.body);
   let Some(parsed) = SupportedLanguages::parse(&body) else {
      return HashMap::new();
   };
   let map = parsed
      .source_languages
      .into_iter()
      .map(|entry| (entry.language, entry.name))
      .collect::<HashMap<_, _>>();
   LANGUAGE_NAMES.with_borrow_mut(|slot| *slot = Some(map.clone()));
   map
}

async fn language_name(code: &str) -> String {
   let map = language_names().await;
   map.get(code).cloned().unwrap_or_else(|| code.to_owned())
}

async fn google(text: &str, source: &str, target: &str) -> Result<Translation, String> {
   let query = [
      ("params.client", "gtx"),
      ("dataTypes", "TRANSLATION"),
      ("key", GOOGLE_KEY),
      ("query.sourceLanguage", source),
      ("query.targetLanguage", target),
      ("query.text", text),
   ]
   .iter()
   .map(|(name, value)| format!("{name}={}", url_encode(value)))
   .collect::<Vec<_>>()
   .join("&");
   let response = fetch(HttpRequest {
      method:  HttpMethod::Get,
      url:     format!("https://translate-pa.googleapis.com/v1/translate?{query}"),
      headers: vec![],
      body:    None,
   })
   .await?;
   if response.status != 200 {
      return Err(format!("Google answered {}", response.status));
   }
   let body = String::from_utf8_lossy(&response.body);
   let Some(parsed) = GoogleResponse::parse(&body) else {
      return Err("Google answered something that is not JSON".to_owned());
   };
   let label = language_name(&parsed.source_language).await;
   Ok(Translation {
      text: parsed.translation,
      from: parsed.source_language,
      label,
   })
}

async fn kagi(
   token: &str,
   best: bool,
   text: &str,
   source: &str,
   target: &str,
) -> Result<Translation, String> {
   let body = KagiBody {
      text:            text.to_owned(),
      source_lang:     source.to_owned(),
      target_lang:     target.to_owned(),
      skip_definition: true,
      model:           if best {
         "best".to_owned()
      } else {
         "standard".to_owned()
      },
   }
   .to_json();
   let response = fetch(HttpRequest {
      method:  HttpMethod::Post,
      url:     format!(
         "https://translate.kagi.com/api/translate?token={}",
         url_encode(token)
      ),
      headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
      body:    Some(body.into_bytes()),
   })
   .await?;
   match response.status {
      200 => {},
      429 => {
         write(Level::Warn, "Kagi quota exceeded, using Google");
         return google(text, source, target).await;
      },
      401 | 403 => return Err("Kagi rejected the session token".to_owned()),
      status => {
         let text = String::from_utf8_lossy(&response.body).into_owned();
         return Err(format!("Kagi answered {status}: {text}"));
      },
   }
   let body = String::from_utf8_lossy(&response.body);
   let Some(parsed) = KagiResponse::parse(&body) else {
      return Err("Kagi answered something that is not JSON".to_owned());
   };
   let detected = parsed.detected_language;
   Ok(Translation {
      text:  parsed.translation,
      from:  detected
         .as_ref()
         .map(|lang| lang.iso.clone())
         .unwrap_or_default(),
      label: detected.map(|lang| lang.label).unwrap_or_default(),
   })
}

async fn translate(
   text: &str,
   source: &str,
   target: &str,
   service: Service,
   token: &str,
) -> Result<Translation, String> {
   match service {
      Service::Google => google(text, source, target).await,
      Service::Kagi => {
         if token.trim().is_empty() {
            write(
               Level::Warn,
               "Kagi is selected without a session token, using Google",
            );
            google(text, source, target).await
         } else {
            kagi(token.trim(), false, text, source, target).await
         }
      },
      Service::KagiBest => {
         if token.trim().is_empty() {
            write(
               Level::Warn,
               "Kagi is selected without a session token, using Google",
            );
            google(text, source, target).await
         } else {
            kagi(token.trim(), true, text, source, target).await
         }
      },
   }
}

fn url_encode(value: &str) -> String {
   let mut out = String::with_capacity(value.len());
   for byte in value.as_bytes() {
      match *byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
            out.push(*byte as char)
         },
         _ => out.push_str(&format!("%{byte:02X}")),
      }
   }
   out
}

fn redraw(id: u64) {
   for decorator in [&DECORATOR, &NOTE] {
      decorator.with_borrow(|slot| {
         if let Some(decorator) = slot.as_ref() {
            decorator.invalidate(Some(id));
         }
      });
   }
}

fn show_under(id: u64, text: String, label: Option<String>) {
   NOTES.with_borrow_mut(|notes| {
      notes.retain(|(key, _)| *key != id);
      notes.push((id, Shown { text, label }));
      if notes.len() > MAX_NOTES {
         notes.remove(0);
      }
   });
   redraw(id);
}

async fn translate_message(id: u64, content: &str, quiet: bool) {
   if content.trim().is_empty() {
      return;
   }
   let options = Options::load();
   let source = Language::From.get(&options);
   let target = Language::To.get(&options);
   let translation = match translate(
      content.trim(),
      &source,
      &target,
      options.service,
      &options.kagi_token,
   )
   .await
   {
      Ok(translation) => translation,
      Err(err) => {
         if !quiet {
            show_under(id, format!("Translation failed: {err}"), None);
         } else {
            write(Level::Warn, &format!("translating {id}: {err}"));
         }
         return;
      },
   };
   if base_language(&translation.from) == base_language(&target)
      || translation.text.trim() == content.trim()
   {
      if !quiet {
         let name = language_name(&base_language(&target)).await;
         show_under(id, format!("Already in {name}"), None);
      }
      return;
   }
   show_under(id, translation.text, Some(translation.label));
}

struct Translate;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, http, messages],
   description: "Translates messages from the message menu or a chat bar button, or every message in selected channels, and your own before they are sent, using Kagi or Google",
   version: "0.4.0",
   author: "amaanq, Ven, AshtonMemer, koish1",
   min_sunbird: "2026.12.17.0700",
)]
impl Plugin for Translate {
   async fn init() -> Result<(), String> {
      let subscription = subscribe(0, Event::MessageCreate.name(), Filter {
         channel: None,
         guild:   None,
         author:  None,
      })?;
      let decorator = decorate(0, Decoration::MessageContent.name(), 0)?;
      // Desktop draws a translation as a note with the icon and a Dismiss link.
      if let Ok(note) = decorate(NOTE_TAG, Decoration::MessageContentNote.name(), 0) {
         note.set_link("Dismiss", ")");
         NOTE.set(Some(note));
      }
      let action = add_message_action(0, &MessageAction {
         row:         UiChoice {
            label:  "Translate".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    vec![],
      })?;
      DECORATOR.set(Some(decorator));
      HOOKS.set(Some(subscription));
      ACTION.set(Some(action));
      let options = Options::load();
      follow_show_button(&options);
      follow_auto_translate(options.auto_translate);
      Ok(())
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (BUTTON_TAG, UiEvent::Press) => warn_if_failed(open_dialog_for(&Options::load())),
         (ALTERNATE_TAG, UiEvent::Press) => {
            let on = !Options::load().auto_translate;
            set_auto_translate(on);
            if on && !alert_dismissed() {
               warn_if_failed(open_alert());
            }
         },
         (FROM_TAG, UiEvent::Input(code)) => Language::From.set(&code),
         (TO_TAG, UiEvent::Input(code)) => Language::To.set(&code),
         (SENT_FROM_TAG, UiEvent::Input(code)) => Language::SentFrom.set(&code),
         (SENT_TO_TAG, UiEvent::Input(code)) => Language::SentTo.set(&code),
         (AUTO_TAG, UiEvent::Toggled(on)) => set_auto_translate(on),
         (DONT_SHOW_TAG, UiEvent::Toggled(on)) => {
            if let Err(err) = storage::set(DISMISSED_ALERT, if on { "true" } else { "false" }) {
               write(Level::Warn, &format!("saving the alert: {}", err.name()));
            }
         },
         (GOT_IT_TAG, UiEvent::Press) | (ALERT_TAG, UiEvent::Dismissed) => ALERT.set(None),
         (DISABLE_TAG, UiEvent::Press) => {
            set_auto_translate(false);
            ALERT.set(None);
         },
         (DIALOG_TAG, UiEvent::Dismissed) => DIALOG.set(None),
         _ => {},
      }
   }

   async fn send_later(_tag: u32, content: String, _place: Place) -> Option<String> {
      let options = Options::load();
      if !options.auto_translate || content.trim().is_empty() {
         return None;
      }
      let source = Language::SentFrom.get(&options);
      let target = Language::SentTo.get(&options);
      // A failure sends the message as typed.
      match translate(
         &content,
         &source,
         &target,
         options.service,
         &options.kagi_token,
      )
      .await
      {
         Ok(translation) => (translation.text != content).then_some(translation.text),
         Err(err) => {
            toast(&format!("Translation failed: {err}"));
            None
         },
      }
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::ShowButton => follow_show_button(&options),
         OptionsKey::AutoTranslate => follow_auto_translate(options.auto_translate),
         // The languages of one service mean nothing to another, and the
         // setting is the newer say.
         OptionsKey::Service => {
            for language in Language::ALL {
               language.forget();
            }
         },
         OptionsKey::Target => Language::To.forget(),
         _ => {},
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let Some(message) = payload.message() else {
         return;
      };
      let Some(id) = message.id() else {
         return;
      };
      let Some(channel) = message.channel() else {
         return;
      };
      let options = Options::load();
      let enabled = options
         .channels
         .split(',')
         .filter_map(|part| part.trim().parse::<u64>().ok())
         .any(|id| id == channel);
      if !enabled {
         return;
      }
      let content = message.content().unwrap_or_default();
      translate_message(id, &content, true).await;
   }

   fn action_visible(_tag: u32, message: &sunbird::plugin::entities::Message) -> bool {
      message
         .content()
         .is_some_and(|content| !content.trim().is_empty())
   }

   async fn message_action(
      _tag: u32,
      _child: Option<u32>,
      message: &sunbird::plugin::entities::Message,
   ) {
      let Some(id) = message.id() else {
         return;
      };
      let content = message.content().unwrap_or_default();
      translate_message(id, &content, false).await;
   }

   fn render(tag: u32, id: u64) -> Option<Rendered> {
      let piece = |text: String, icons| {
         Piece {
            text,
            color: None,
            icons,
         }
      };
      let noted = NOTE.with_borrow(Option::is_some);
      NOTES.with_borrow(|notes| {
         let (_, Shown { text, label }) = notes.iter().find(|(key, _)| *key == id)?;
         let pieces = match label {
            // The link and its closing bracket follow the last piece.
            Some(label) if tag == NOTE_TAG => {
               let glyph = Glyph {
                  art:   GlyphArt::Svg(ICON.replace("#000", "currentColor")),
                  color: None,
                  uri:   None,
               };
               vec![
                  piece(text.clone(), vec![glyph]),
                  piece(format!("(translated from {label} - "), vec![]),
               ]
            },
            Some(_) if noted => return None,
            Some(label) => vec![piece(format!("{text} ({label})"), vec![])],
            None if tag == NOTE_TAG => return None,
            None => vec![piece(text.clone(), vec![])],
         };
         Some(Rendered { pieces, tint: None })
      })
   }

   async fn link_pressed(_tag: u32, id: u64) {
      NOTES.with_borrow_mut(|notes| notes.retain(|(key, _)| *key != id));
      redraw(id);
   }
}
