import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const worker = readFileSync(new URL(
  "../crates/imauth-core/src/application/login/cineaste.js", import.meta.url,
), "utf8");

function loginPage(url, topFrame = true) {
  let checkbox;
  let onMutation;
  const window = {};
  window.top = topFrame ? window : {};
  vm.runInNewContext(worker, {
    window,
    location: new URL(url),
    document: { querySelector: () => checkbox },
    MutationObserver: class {
      constructor(callback) { onMutation = callback; }
      observe() {}
    },
  });
  return {
    render: (element) => {
      checkbox = element;
      onMutation?.();
    },
  };
}

test("initializes a delayed checkbox once per element and preserves user changes", () => {
  const page = loginPage("https://cineaste.co.kr/bbs/login.php?url=%2F");
  const checkbox = { checked: false };
  page.render(checkbox);
  assert.equal(checkbox.checked, true);
  checkbox.checked = false;
  page.render(checkbox);
  assert.equal(checkbox.checked, false);
  const replacement = { checked: false };
  page.render(replacement);
  assert.equal(replacement.checked, true);
});

test("preserves checkboxes on other pages, origins, and frames", () => {
  for (const [url, topFrame] of [
    ["https://www.cineaste.co.kr/bbs/register.php", true],
    ["https://example.com/bbs/login.php", true],
    ["https://www.cineaste.co.kr/bbs/login.php", false],
  ]) {
    const checkbox = { checked: false };
    loginPage(url, topFrame).render(checkbox);
    assert.equal(checkbox.checked, false);
  }
});
