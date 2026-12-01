(() => {
    // bitwarden.js marks the form it submits. The first document after that
    // submission is the provider's answer; a rejection there is often an
    // alert() (Gnuboard's login_check.php, Novelpia's /proc/login), which
    // would block the page the viewer later hands to the user. Record it
    // instead; bitwarden.rs still accepts the login when the session cookie
    // is there (Novelpia greets a successful login with an alert). Logins
    // the user submits keep the native dialog.
    if (window !== window.top) {
        return;
    }
    let submitted = null;
    try {
        submitted = sessionStorage.getItem("imauth-login-submitted");
        sessionStorage.removeItem("imauth-login-submitted");
    } catch {}
    if (submitted === null) {
        return;
    }
    window.alert = (message) => {
        try {
            sessionStorage.setItem("imauth-login-rejected", String(message ?? ""));
        } catch {}
    };
})();
