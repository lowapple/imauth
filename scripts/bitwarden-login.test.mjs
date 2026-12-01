import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const worker = readFileSync(new URL(
  "../crates/imauth-core/src/application/login/bitwarden.js", import.meta.url,
), "utf8");
const loginUrl = "https://www.instagram.com/accounts/login/";

function otpPage({ action = loginUrl, multiple = false, captcha = false } = {}) {
  class HTMLInputElement {
    get value() { return this.currentValue; }
    set value(value) { this.currentValue = value; }
    dispatchEvent() {}
    getClientRects() { return [{}]; }
  }

  let submits = 0;
  const button = {
    type: "submit",
    getClientRects: () => [{}],
    hasAttribute: () => false,
    click: () => submits++,
  };
  const input = new HTMLInputElement();
  input.form = {
    method: "post",
    action,
    querySelector: () => null,
    querySelectorAll: () => [button],
  };
  const top = {};
  top.top = top;
  const context = {
    URL,
    HTMLInputElement,
    Event: class {},
    window: top,
    location: new URL("https://www.instagram.com/accounts/login/two_factor"),
    document: {
      querySelector: () => captcha ? {} : null,
      querySelectorAll: () => multiple ? [input, new HTMLInputElement()] : [input],
    },
    setTimeout: (fn) => fn(),
  };
  return {
    run: (settings) => vm.runInNewContext(worker, context)({ loginUrl, ...settings }),
    value: () => input.value,
    submits: () => submits,
  };
}

test("submits a code through a recognized same-origin OTP form", () => {
  const page = otpPage();
  assert.equal(page.run({ mode: "inspect" }), "otp");
  assert.equal(page.run({ mode: "otp", code: "018429" }), "submitted");
  assert.equal(page.value(), "018429");
  assert.equal(page.submits(), 1);
});

test("leaves cross-origin, ambiguous, and CAPTCHA forms untouched", () => {
  for (const options of [{ action: "https://example.test" }, { multiple: true }, { captcha: true }]) {
    const page = otpPage(options);
    assert.equal(page.run({ mode: "otp", code: "018429" }), "waiting");
    assert.equal(page.value(), undefined);
    assert.equal(page.submits(), 0);
  }
});
