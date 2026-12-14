//! `/feedback`: exact Material 3 HTML acceptance page from
//! `surface/docs/material-web/acceptance-page.md`.
//!
//! Zero islands, zero `<script>`, zero `style` attributes, zero `on*` handlers,
//! strict `Security::csp(Csp::new())` with no extra sources.

use unicode_segmentation::UnicodeSegmentation;
use weave::{Cookie, Head, HeadProps, PageRequest, PageResult, View, view};
use weave_surface::{
    ButtonAction, ButtonAppearance, ButtonOptions, ButtonSize, CardContent, CardKind, CardOptions,
    MaterialSymbol, SubmitAction, SurfaceStyles, SurfaceStylesProps, TextFieldAppearance,
    TextFieldCounterOptions, TextFieldKind, TextFieldLines, TextFieldOptions, button, card,
    text_field,
};

const FLASH_COOKIE: &str = "feedback_flash";
const MESSAGE_LIMIT: usize = 200;

const FEEDBACK_CSS: &str = r#"
@layer app-base, surface-material;
@layer app-base {
  *, *::before, *::after {
    box-sizing: border-box;
  }
  html, body {
    margin: 0;
    padding: 0;
    max-inline-size: 100%;
    overflow-x: clip;
    font-family: var(--md-ref-typeface-plain, system-ui, sans-serif);
    background-color: var(--md-sys-color-background, Canvas);
    color: var(--md-sys-color-on-background, CanvasText);
  }
  .feedback-page {
    inline-size: 100%;
    max-inline-size: 32rem;
    margin-inline: auto;
    padding: 1rem;
  }
  .feedback-notice {
    margin-block: 0 1rem;
    padding: 0.75rem 1rem;
    border-radius: 0.5rem;
    background-color: var(--md-sys-color-secondary-container, Canvas);
    color: var(--md-sys-color-on-secondary-container, CanvasText);
    border: 1px solid var(--md-sys-color-outline-variant, CanvasText);
  }
  .feedback-form {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    inline-size: 100%;
    min-inline-size: 0;
  }
  .feedback-form .sm-text-field {
    --sm-text-field-width: 100%;
  }
  .feedback-actions {
    display: flex;
    justify-content: flex-end;
  }
}
"#;

struct FormState<'a> {
    base_path: &'a str,
    email: &'a str,
    message: &'a str,
    email_error: Option<&'a str>,
    message_error: Option<&'a str>,
    sent: bool,
}

fn is_valid_email(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

fn render_feedback(state: FormState<'_>) -> View {
    let mut email_opts = TextFieldOptions::new("feedback-email", "email", "Email")
        .appearance(TextFieldAppearance::Outlined)
        .kind(TextFieldKind::Email)
        .value(state.email)
        .required(true);
    if let Some(error) = state.email_error {
        email_opts = email_opts.error(error).autofocus(true);
    }

    let mut message_opts = TextFieldOptions::new("feedback-message", "message", "Message")
        .appearance(TextFieldAppearance::Filled)
        .lines(TextFieldLines::Grow)
        .value(state.message)
        .required(true)
        .counter_options(TextFieldCounterOptions::new(MESSAGE_LIMIT));
    if let Some(error) = state.message_error {
        message_opts = message_opts.error(error);
        if state.email_error.is_none() {
            message_opts = message_opts.autofocus(true);
        }
    }

    let email_field = text_field(email_opts);
    let message_field = text_field(message_opts);
    let send_button = button(
        ButtonOptions::new(
            "feedback-send",
            "Send",
            ButtonAction::Submit(SubmitAction::new()),
        )
        .appearance(ButtonAppearance::Filled)
        .size(ButtonSize::Small)
        .leading_icon(MaterialSymbol::Send),
    );

    let form_view = view! {
        <form class="feedback-form" method="post" novalidate>
            {email_field}
            {message_field}
            <div class="feedback-actions">
                {send_button}
            </div>
        </form>
    };

    let feedback_card = card(
        CardOptions::new("feedback-card")
            .kind(CardKind::Outlined)
            .heading_level(2),
        CardContent::new()
            .title("Send feedback")
            .body(form_view),
    );

    let notice = state.sent.then(|| {
        view! {
            <p class="feedback-notice" role="status">"Sent."</p>
        }
    });

    let base = state.base_path.to_owned();
    view! {
        <Head>
            <title>"Send feedback"</title>
            <SurfaceStyles base_path=base/>
            <style>{FEEDBACK_CSS}</style>
        </Head>
        <main class="feedback-page">
            {notice}
            {feedback_card}
        </main>
    }
}

pub async fn page(request: PageRequest) -> PageResult {
    let sent = request.cookie(FLASH_COOKIE).is_some();
    let view = render_feedback(FormState {
        base_path: request.base_path(),
        email: "",
        message: "",
        email_error: None,
        message_error: None,
        sent,
    });
    let result = PageResult::from(view);
    if sent {
        result.cookie(Cookie::remove(FLASH_COOKIE).not_secure())
    } else {
        result
    }
}

pub async fn action(request: PageRequest) -> PageResult {
    let raw_email = request.form("email").unwrap_or_default().to_owned();
    let raw_message = request.form("message").unwrap_or_default().to_owned();

    let email_error = if raw_email.trim().is_empty() {
        Some("Enter your email address.")
    } else if !is_valid_email(&raw_email) {
        Some("Enter a valid email address.")
    } else {
        None
    };

    let message_graphemes = raw_message.graphemes(true).count();
    let message_error = if raw_message.trim().is_empty() {
        Some("Enter a message.")
    } else if message_graphemes > MESSAGE_LIMIT {
        Some("Message must be 200 characters or fewer.")
    } else {
        None
    };

    if email_error.is_none() && message_error.is_none() {
        return PageResult::Redirect("/feedback".to_owned())
            .cookie(Cookie::new(FLASH_COOKIE, "sent").not_secure());
    }

    let view = render_feedback(FormState {
        base_path: request.base_path(),
        email: &raw_email,
        message: &raw_message,
        email_error,
        message_error,
        sent: false,
    });
    PageResult::from(view).status(422)
}
