import assert from "node:assert/strict";
import test from "node:test";

import {
  artifactDirectoryName,
  redactHeaders,
  redactFormBody,
  redactHtml,
  redactPostData,
  redactQueryParameters,
  redactUrl,
  redactValue,
  scanSanitizedText,
} from "./provider-record-redaction.mjs";

test("builds a filesystem-safe domain and timestamp directory", () => {
  assert.equal(
    artifactDirectoryName("Login.Example.com", new Date(2026, 7, 24, 14, 5, 9)),
    "login.example.com-20260824_140509",
  );
  assert.deepEqual(
    redactQueryParameters([{ name: "code", value: "live-code" }, { name: "lang", value: "ko" }]),
    [{ name: "code", value: "[REDACTED]" }, { name: "lang", value: "ko" }],
  );
});

test("redacts authentication material without hiding ordinary network metadata", () => {
  assert.deepEqual(
    redactHeaders({
      authorization: "Bearer live-token",
      cookie: "session=live-cookie",
      "content-type": "application/json",
    }),
    {
      authorization: "[REDACTED]",
      cookie: "[REDACTED]",
      "content-type": "application/json",
    },
  );
  assert.equal(
    redactUrl("https://example.com/callback?code=live-code&lang=ko"),
    "https://example.com/callback?code=%5BREDACTED%5D&lang=ko",
  );
});

test("redacts form values and reports remaining secrets", () => {
  const html = '<input name="password" value="hunter2"><input name="q" value="naver">';
  const redacted = redactHtml(html);
  assert.match(redacted, /name="password" value="\[REDACTED\]"/);
  assert.match(redacted, /name="q" value="naver"/);
  assert.deepEqual(scanSanitizedText(redacted), []);
  assert.notDeepEqual(scanSanitizedText("Authorization: Bearer live-token"), []);
});

test("always removes browser cookie values", () => {
  const cookies = redactValue([
    { name: "NID_AUT", value: "live-cookie", domain: ".naver.com", path: "/" },
  ]);
  assert.equal(cookies[0].name, "NID_AUT");
  assert.equal(cookies[0].value, "[REDACTED]");
});

test("redacts captcha responses and account identifiers in form bodies", () => {
  const body = "original-url=%2Fbbs%2Flogin.php&cf-turnstile-response=1.live-turnstile-token-value";
  assert.equal(
    redactFormBody(body),
    "original-url=%2Fbbs%2Flogin.php&cf-turnstile-response=%5BREDACTED%5D",
  );
  assert.equal(
    redactFormBody("url=https%3A%2F%2Fcineaste.co.kr&mb_id=someone&mb_password=pw&auto_login=on"),
    "url=https%3A%2F%2Fcineaste.co.kr&mb_id=%5BREDACTED%5D&mb_password=%5BREDACTED%5D&auto_login=on",
  );
  assert.deepEqual(
    redactPostData({ mimeType: "application/x-www-form-urlencoded", text: "g-recaptcha-response=abcdefghijk&wr_id=1&bo_table=x" }),
    { mimeType: "application/x-www-form-urlencoded", text: "g-recaptcha-response=%5BREDACTED%5D&wr_id=%5BREDACTED%5D&bo_table=x" },
  );
  assert.deepEqual(scanSanitizedText(`"text": "${body}"`), ["captcha-response"]);
  assert.deepEqual(scanSanitizedText(`"text": "${redactFormBody(body)}"`), []);
});

test("redacts captcha answers in JSON and multipart bodies and finds leftovers", () => {
  const json = redactPostData({ mimeType: "application/json", text: '{"g-recaptcha-response":"abcdefghijkl","lang":"ko"}' });
  assert.deepEqual(JSON.parse(json.text), { "g-recaptcha-response": "[REDACTED]", lang: "ko" });
  const multipart = [
    "--b",
    'Content-Disposition: form-data; name="cf-turnstile-response"',
    "",
    "0.live-turnstile-token",
    "--b",
    'Content-Disposition: form-data; name="bo_table"',
    "",
    "psd_caption",
    "--b--",
  ].join("\r\n");
  const redacted = redactPostData({ mimeType: "multipart/form-data; boundary=b", text: multipart }).text;
  assert.ok(redacted.includes('name="cf-turnstile-response"\r\n\r\n[REDACTED]'));
  assert.ok(redacted.includes("psd_caption"));
  assert.deepEqual(scanSanitizedText('{"g-recaptcha-response": "abcdefghijkl"}'), ["captcha-response"]);
  assert.deepEqual(scanSanitizedText(multipart), ["captcha-response"]);
  assert.deepEqual(scanSanitizedText(redacted), []);
});

test("accepts URL-encoded markers but still finds real secrets", () => {
  assert.deepEqual(scanSanitizedText("mb_id=%5BREDACTED%5D&mb_password=%5BREDACTED%5D"), []);
  assert.deepEqual(scanSanitizedText("mb_password=hunter2"), ["sensitive-assignment"]);
});

test("redacts download nonces in links and nested encoded URLs", () => {
  const html = '<a href="download.php?wr_id=1&no=0&nonce=4363656e|1796099346|8141dba3">x</a> u=https%3A%2F%2Fx%2Fdownload.php%3Fno%3D0%26nonce%3D4363656e%7C1796099346%7C8141dba3&y=1';
  const redacted = redactHtml(html);
  assert.ok(redacted.includes("nonce=[REDACTED]"));
  assert.ok(redacted.includes("nonce%3D%5BREDACTED%5D&y=1"));
  assert.ok(!redacted.includes("8141dba3"));
  assert.deepEqual(scanSanitizedText(html), ["nonce"]);
  assert.deepEqual(scanSanitizedText(redacted), []);
  assert.equal(
    redactUrl("https://cineaste.co.kr/bbs/download.php?no=0&nonce=abc"),
    "https://cineaste.co.kr/bbs/download.php?no=0&nonce=%5BREDACTED%5D",
  );
});

test("redacts Gnuboard member identifiers", () => {
  const html = `<a onclick="showSideView(this, 'someone1', 'Nick', 'aGVsbG8=', '');"><img src="https://cineaste.co.kr/data/member_image/so/someone1.gif"></a><a href="board.php?bo_table=x&amp;sfl=mb_id,1&amp;stx=someone1">글</a>`;
  const redacted = redactHtml(html);
  assert.ok(!redacted.includes("someone1"));
  assert.ok(!redacted.includes("Nick"));
  assert.ok(redacted.includes("member_image/[REDACTED].gif"));
});

test("redacts account numbers in query strings, JSON keys, and cookie names", () => {
  const url = redactUrl("https://novelpia.com/proc/payment?cmd=check&mem_no=4013944&_=1796107879408");
  assert.match(url, /mem_no=%5BREDACTED%5D/);
  assert.match(url, /cmd=check/);
  assert.match(url, /_=1796107879408/);
  assert.deepEqual(
    redactQueryParameters([{ name: "mem_no", value: "4013944" }, { name: "cmd", value: "check" }]),
    [{ name: "mem_no", value: "[REDACTED]" }, { name: "cmd", value: "check" }],
  );
  assert.deepEqual(redactValue({ member_id: 4013944, user_no: "1", memo: "x" }), {
    member_id: "[REDACTED]", user_no: "[REDACTED]", memo: "x",
  });
  const [cookie, analytics] = redactValue([
    { name: "is_member_4013944_gift_trial_emoticon", value: "1", domain: ".novelpia.com" },
    { name: "_ga_X2P0SJ3118", value: "x", domain: ".novelpia.com" },
  ]);
  assert.equal(cookie.name, "is_member_[REDACTED]_gift_trial_emoticon");
  assert.equal(analytics.name, "_ga_X2P0SJ3118");
});

test("redacts every login body value whatever the field is called", () => {
  // Novelpia posts the password as `wd`; no name list predicted it.
  assert.equal(
    redactFormBody("redirectrurl=&email=someone%40example.test&wd=hunter2hunter2"),
    "redirectrurl=&email=%5BREDACTED%5D&wd=%5BREDACTED%5D",
  );
  const multipart = ["--b", 'Content-Disposition: form-data; name="wd"', "", "hunter2", "--b", 'Content-Disposition: form-data; name="lang"', "", "ko", "--b--"].join("\r\n");
  const redacted = redactPostData({ mimeType: "multipart/form-data; boundary=b", text: multipart }).text;
  assert.ok(redacted.includes('name="wd"\r\n\r\n[REDACTED]'));
  assert.ok(redacted.includes('name="lang"\r\n\r\nko'));
  assert.deepEqual(
    JSON.parse(redactPostData({ mimeType: "application/json", text: '{"mem_no":4013944,"cmd":"check","pw":"x"}' }).text),
    { mem_no: "[REDACTED]", cmd: "check", pw: "[REDACTED]" },
  );
});

test("redacts account numbers assigned in page scripts and finds leftovers", () => {
  const html = "<script>const mem_no = 4013944; let page = 2;</script>";
  const redacted = redactHtml(html);
  assert.equal(redacted, "<script>const mem_no = [REDACTED]; let page = 2;</script>");
  assert.deepEqual(scanSanitizedText(html), ["account-number"]);
  assert.deepEqual(scanSanitizedText(redacted), []);
});
