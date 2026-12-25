//! The sign-in pages, which work without the frontend because its files need a session too.

use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

const STYLE: &str = "\
:root{color-scheme:light dark;font:16px/1.5 system-ui,sans-serif}\
body{margin:0;min-height:100vh;display:grid;place-items:center}\
main{width:min(20rem,calc(100vw - 2rem))}\
h1{font-size:1.5rem}\
label{display:block;margin-bottom:.25rem}\
input,button,.button{box-sizing:border-box;width:100%;font:inherit;padding:.6rem;border-radius:.4rem;\
border:1px solid #767676;margin-bottom:.75rem}\
button,.button{display:block;text-align:center;text-decoration:none;cursor:pointer;color:#fff;\
background:#1f5f4a;border-color:#1f5f4a}";

pub enum Page<'a> {
    SignIn {
        message: Option<&'a str>,
        oidc_url: Option<&'a str>,
        password: bool,
        next: &'a str,
    },
    Message {
        title: &'a str,
        message: &'a str,
    },
}

impl Page<'_> {
    pub fn respond(self, status: StatusCode) -> Response {
        let (title, body) = match self {
            Self::SignIn {
                message,
                oidc_url,
                password,
                next,
            } => {
                let message = message.map_or(String::new(), |message| {
                    format!("<p role=\"status\">{}</p>", escape(message))
                });
                let oidc = oidc_url.map_or(String::new(), |url| {
                    let url = escape(url);
                    format!("<a class=\"button\" href=\"{url}\">Sign in with your account</a>")
                });
                let password = if password {
                    format!(
                        "<form method=\"post\" action=\"/auth/sign-in\">\
                         <input type=\"hidden\" name=\"next\" value=\"{}\">\
                         <label for=\"password\">Password</label>\
                         <input id=\"password\" name=\"password\" type=\"password\" required autofocus \
                         autocomplete=\"current-password\">\
                         <button>Sign in</button></form>",
                        escape(next)
                    )
                } else {
                    String::new()
                };
                ("Sign in to rooted", format!("{message}{oidc}{password}"))
            }
            Self::Message { title, message } => (
                title,
                format!(
                    "<p>{}</p><a class=\"button\" href=\"/auth/sign-in?signed_out=1\">\
                     Back to sign-in</a>",
                    escape(message)
                ),
            ),
        };
        let title = escape(title);
        let html = format!(
            "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width\"><title>{title}</title>\
             <style>{STYLE}</style><main><h1>{title}</h1>{body}</main></html>"
        );
        let headers = [
            (header::CACHE_CONTROL, "no-store"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; \
                 frame-ancestors 'none'; base-uri 'none'",
            ),
            // Browsers must still name this page's address when they submit the form.
            (header::REFERRER_POLICY, "same-origin"),
        ];
        (status, headers, Html(html)).into_response()
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
