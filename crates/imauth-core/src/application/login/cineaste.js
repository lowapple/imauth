(() => {
    if (window !== window.top || !["https://cineaste.co.kr", "https://www.cineaste.co.kr"].includes(location.origin) ||
        location.pathname !== "/bbs/login.php") {
        return;
    }

    // A challenge or asynchronous rendering can delay the form. Initialize
    // each checkbox once so an explicit user change is preserved.
    const initialized = new WeakSet();
    const enableAutoLogin = () => {
        const checkbox = document.querySelector('form input#login_auto_login[type="checkbox"]');
        if (checkbox && !initialized.has(checkbox)) {
            initialized.add(checkbox);
            // Gnuboard's click handler opens a confirmation dialog.
            checkbox.checked = true;
        }
    };
    new MutationObserver(enableAutoLogin).observe(document, {childList: true, subtree: true});
    enableAutoLogin();
})();
