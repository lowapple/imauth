((settings) => {
    const login = new URL(settings.loginUrl);
    if (window.top !== window) return "waiting";
    if (settings.mode === "inspect" && settings.munpia && location.origin === "https://www.munpia.com") {
        return "complete";
    }
    const captcha = () => document.querySelector(".g-recaptcha, iframe[src*='/recaptcha/']");
    if (settings.mode === "inspect") {
        // submission.js records the provider's rejection alert after a submit made here.
        let rejected = null;
        try {
            rejected = sessionStorage.getItem("imauth-login-rejected");
            sessionStorage.removeItem("imauth-login-rejected");
        } catch {}
        if (rejected !== null) return "rejected";
    }
    if (settings.mode === "inspect" && settings.novelpia && location.origin === "https://novelpia.com") {
        // Every page renders for guests; stale cookies stay in the browser
        // after Novelpia drops a session, so only the page tells.
        if ([...document.scripts].some((script) => /\bconst mem_no\s*=\s*[1-9]/.test(script.textContent))) {
            return "complete";
        }
        return "waiting";
    }
    if (settings.mode === "inspect" && settings.cineaste &&
        ["https://cineaste.co.kr", "https://www.cineaste.co.kr"].includes(location.origin)) {
        if (captcha()) return "challenge";
        return ["/bbs/login.php", "/bbs/login_check.php"].includes(location.pathname) ? "waiting" : "complete";
    }
    if (location.origin !== login.origin) return "waiting";

    const buttons = (root) => [...root.querySelectorAll("button, input[type=submit], a")];
    const visible = (control) => control && !control.disabled && control.getClientRects().length > 0;
    const one = (matches) => matches.length === 1 ? matches[0] : null;
    const submitButton = (form) => one([...form.querySelectorAll("button, input[type=submit]")].filter(button => button.type === "submit"));
    const safeForm = (form, button) => form && button && form.method === "post" &&
        new URL(form.action).origin === login.origin &&
        !button.hasAttribute("formaction") && !button.hasAttribute("formmethod") &&
        !button.hasAttribute("formtarget") && (!form.target || form.target === "_self");
    const otp = () => one([...document.querySelectorAll("input[autocomplete=one-time-code]")].filter(visible));

    if (settings.mode === "inspect") {
        if (settings.munpia && location.pathname === "/memberPasswordChange") return "password-change";
        if (captcha()) return "challenge";
        if (otp()) return "otp";
        if (!settings.munpia && !location.pathname.startsWith("/accounts/login") &&
            !location.pathname.startsWith("/accounts/two_factor") && !location.pathname.startsWith("/challenge")) {
            return "complete";
        }
        return "waiting";
    }
    if (settings.mode === "defer") {
        if (login.hostname !== "nssl.munpia.com" || location.pathname !== "/memberPasswordChange") return "waiting";
        const control = one(buttons(document).filter(node =>
            visible(node) && (node.value || node.textContent).trim() === "다음에 변경하기"));
        if (!control) return "waiting";
        setTimeout(() => control.click(), 0);
        return "submitted";
    }
    if (captcha()) return "waiting";
    const fill = (input, value) => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, value);
        input.dispatchEvent(new Event("input", {bubbles: true}));
        input.dispatchEvent(new Event("change", {bubbles: true}));
    };
    if (settings.mode === "otp") {
        const input = otp();
        const form = input?.form;
        const button = form && submitButton(form);
        if (!safeForm(form, button) || form.querySelector("input[type=password]")) return "waiting";
        fill(input, settings.code);
        if (!visible(button)) return "waiting";
        setTimeout(() => button.click(), 0);
        return "submitted";
    }
    if (location.pathname !== login.pathname) return "waiting";
    const username = one([...document.querySelectorAll(settings.fields[0])].filter(visible));
    const password = one([...document.querySelectorAll(settings.fields[1])].filter(visible));
    const form = password?.form;
    const button = form && submitButton(form);
    if (!visible(username) || !visible(password) || password.type !== "password" ||
        username.form !== form || !safeForm(form, button)) return "waiting";
    fill(username, settings.username);
    fill(password, settings.password);
    if (!visible(button)) return "waiting";
    try {
        sessionStorage.removeItem("imauth-login-rejected");
        sessionStorage.setItem("imauth-login-submitted", "1");
    } catch {}
    setTimeout(() => button.click(), 0);
    return "submitted";
})
