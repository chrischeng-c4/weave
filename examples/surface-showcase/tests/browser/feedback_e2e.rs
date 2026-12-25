//! Headless Chromium acceptance tests for `/feedback` (zero-JS & strict CSP).

use weave_browser_test::{Page, TestServer};

use crate::support::app_router;

const EMAIL_INPUT: &str = "input[name=email]";
const MESSAGE_INPUT: &str = "textarea[name=message]";
const SUBMIT_BTN: &str = "button[type=submit]";

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn feedback_acceptance_in_chromium_without_javascript() {
    let server = TestServer::start(app_router()).await;
    let page = Page::open().await;
    page.disable_javascript().await;
    page.goto(&server.url("/feedback")).await;

    let tab_order = page
        .eval(
            "[...document.querySelectorAll('main a[href], main button:not(:disabled), \
             main input:not(:disabled), main select:not(:disabled), main textarea:not(:disabled)')]\
             .filter(el => el.tabIndex >= 0).map(el => el.id)",
        )
        .await;
    page.ensure(
        tab_order == serde_json::json!(["feedback-email", "feedback-message", "feedback-send"]),
        &format!("tab order email -> message -> button, got {tab_order}"),
    )
    .await;

    page.expect(
        "accessible group, heading level 2, named textboxes, and Send button",
        "(() => {\
            const group = document.querySelector('[role=\"group\"]');\
            const heading = group && document.getElementById(group.getAttribute('aria-labelledby'));\
            const email = document.getElementById('feedback-email');\
            const msg = document.getElementById('feedback-message');\
            const btn = document.getElementById('feedback-send');\
            return heading && heading.tagName === 'H2' && heading.textContent.trim() === 'Send feedback'\
                && email && email.labels[0]?.textContent.trim() === 'Email'\
                && msg && msg.labels[0]?.textContent.trim() === 'Message'\
                && btn && btn.textContent.trim() === 'Send'\
                && btn.querySelector('svg')?.getAttribute('aria-hidden') === 'true';\
        })()",
    )
    .await;

    page.click(SUBMIT_BTN).await;
    page.wait_for(
        "both error messages visible",
        "document.getElementById('feedback-email-support')?.textContent.includes('Enter your email') \
         && document.getElementById('feedback-message-support')?.textContent.includes('Enter a message')",
    )
    .await;
    page.ensure(page.status() == Some(422), "empty submit returns 422")
        .await;
    // The error text can show before the browser applies `autofocus`, so wait
    // for the focus with the normal timeout instead of checking it once.
    page.wait_for(
        "focus lands in email field on empty 422 submit",
        "document.activeElement?.id === 'feedback-email'",
    )
    .await;
    page.expect(
        "both errors visible and invalid",
        "document.getElementById('feedback-email').getAttribute('aria-invalid') === 'true'\
         && document.getElementById('feedback-message').getAttribute('aria-invalid') === 'true'\
         && document.getElementById('feedback-email-support').getBoundingClientRect().height > 0\
         && document.getElementById('feedback-message-support').getBoundingClientRect().height > 0",
    )
    .await;

    page.type_into(EMAIL_INPUT, "chris@example.com").await;
    page.type_into(MESSAGE_INPUT, "Hello from headless Chromium")
        .await;
    page.click(SUBMIT_BTN).await;
    page.wait_for(
        "Sent. notice",
        "document.querySelector('.feedback-notice')?.textContent.trim() === 'Sent.'",
    )
    .await;
    page.reload().await;
    page.expect(
        "Sent. notice appears only once",
        "!document.querySelector('.feedback-notice')",
    )
    .await;

    page.type_into(EMAIL_INPUT, "enter@example.com").await;
    page.type_into(MESSAGE_INPUT, "Submitted from email field")
        .await;
    page.eval(
        "document.getElementById('feedback-email').focus(); \
         document.getElementById('feedback-email').form.requestSubmit();",
    )
    .await;
    page.wait_for(
        "Sent. after submitting from email field",
        "document.querySelector('.feedback-notice')?.textContent.trim() === 'Sent.'",
    )
    .await;

    page.type_into(EMAIL_INPUT, "invalid-email").await;
    page.eval("document.getElementById('feedback-message').value = '\\nstarts with newline';")
        .await;
    page.click(SUBMIT_BTN).await;
    page.wait_for(
        "422 validation with leading newline",
        "document.getElementById('feedback-email-support')?.textContent.includes('valid email')",
    )
    .await;
    page.expect(
        "textarea preserves leading newline in browser DOM",
        "document.getElementById('feedback-message').value === '\\nstarts with newline'",
    )
    .await;
}

#[tokio::test]
#[ignore = "needs Chromium or Firefox"]
async fn feedback_csp_and_320px_responsive_layout_in_chromium() {
    let server = TestServer::start(app_router()).await;
    let page = Page::open().await;
    page.goto(&server.url("/feedback")).await;

    page.ensure(
        page.violations().is_empty(),
        "zero CSP violations on /feedback",
    )
    .await;
    page.ensure(
        page.console().is_empty(),
        "zero console errors on /feedback",
    )
    .await;

    page.eval(
        "new Promise((resolve, reject) => {\
            const frame = document.createElement('iframe');\
            frame.id = 'narrow-check';\
            frame.width = '320';\
            frame.height = '640';\
            frame.style.border = '0';\
            frame.onload = () => resolve(true);\
            frame.onerror = reject;\
            frame.src = location.href;\
            document.body.appendChild(frame);\
        })",
    )
    .await;
    page.expect(
        "no horizontal overflow at 320px",
        "(() => {\
            const f = document.getElementById('narrow-check');\
            return f.contentDocument.documentElement.scrollWidth <= f.contentWindow.innerWidth;\
        })()",
    )
    .await;
    page.expect(
        "no horizontal overflow at 320px with 200% font size",
        "(() => {\
            const f = document.getElementById('narrow-check');\
            f.contentDocument.documentElement.style.fontSize = '200%';\
            return f.contentDocument.documentElement.scrollWidth <= f.contentWindow.innerWidth;\
        })()",
    )
    .await;

    page.eval(
        "document.body.append(Object.assign(document.createElement('script'), { text: '1' }))",
    )
    .await;
    page.wait_for_violation().await;
}
