const REDACTED = "[REDACTED]";
const SENSITIVE_KEY = /(?:authorization|proxy-authorization|cookie|set-cookie|password|passwd|passcode|secret|token|api[-_]?key|client[-_]?secret|access[-_]?key|session|csrf|xsrf|oauth|code|state)/i;
// Account identifiers: Novelpia's mem_no, Gnuboard's mb_id, and the usual
// member/user ID and number spellings.
const ACCOUNT_KEY = /(?:^|[^a-z])(?:mem(?:ber)?|mb|user)[-_]?(?:no|id|idx|srl|num)(?:$|[^a-z])/i;
const ACCOUNT_ASSIGNMENT = /(\b(?:const|let|var)\s+(?:mem(?:ber)?|mb|user)[-_]?(?:no|id|idx|srl|num)\s*=\s*["']?)(?!\[REDACTED\])[^\s"';,]+/gi;
const URL_KEY = /(?:code|state|token|secret|password|session|key|auth|ticket|credential|nonce)/i;
// Form fields carry what the user typed and what challenges answered:
// captcha responses (cf-turnstile-response, g-recaptcha-response) and account
// identifiers (mb_id, user_id, username, email) as well as secrets.
const FORM_KEY = /(?:pass|secret|token|key|auth|session|csrf|xsrf|code|state|nonce|response|captcha|user|login[-_]?(?:id|name)|email|account|phone|^id$|[-_]id$)/i;
// Request bodies carry what was typed, under names no list can predict
// (Novelpia posts its password as `wd`). Every value is redacted unless its
// field is a known navigation or option field; FORM_KEY still wins.
const SAFE_BODY_KEY = /^(?:url|original[-_]?url|return[-_]?url|redirect[-_]?r?url|next|auto[-_]?login|idsave|remember(?:[-_]?me)?|bo_table|lang|locale|cmd|mode|act|action|type|format|page|no|js)$/i;
const keepBodyValue = (key) => SAFE_BODY_KEY.test(key) && !FORM_KEY.test(key) && !ACCOUNT_KEY.test(key);
const CAPTCHA_FIELD = "(?:cf-turnstile|g-recaptcha|h-captcha)-response";
// A captcha answer left in a form (`name=value`), JSON (`"name": "value"`), or
// multipart (`name="name"` header, blank line, value) body.
const CAPTCHA_RESPONSE = new RegExp(
  `${CAPTCHA_FIELD}(?:=|["']\\s*:\\s*["']|["'][^\\r\\n]*\\r?\\n\\r?\\n)(?!%5BREDACTED%5D|\\[REDACTED\\])[^&\\s"']{8,}`,
  "i",
);
const MARKER = "(?:\\[REDACTED\\]|%5BREDACTED%5D)";

export function artifactDirectoryName(domain, now = new Date()) {
  const safeDomain = String(domain)
    .toLowerCase()
    .replace(/[^a-z0-9.-]+/g, "-")
    .replace(/^[.-]+|[.-]+$/g, "") || "provider";
  const part = (value) => String(value).padStart(2, "0");
  const timestamp = `${now.getFullYear()}${part(now.getMonth() + 1)}${part(now.getDate())}_${part(now.getHours())}${part(now.getMinutes())}${part(now.getSeconds())}`;
  return `${safeDomain}-${timestamp}`;
}

export function redactHeaders(headers, report) {
  return Object.fromEntries(
    Object.entries(headers ?? {}).map(([key, value]) => {
      if (SENSITIVE_KEY.test(key)) {
        report?.redacted("header", key);
        return [key, REDACTED];
      }
      return [key, redactString(String(value), report)];
    }),
  );
}

export function redactUrl(value, report) {
  try {
    const url = new URL(value);
    for (const key of [...url.searchParams.keys()]) {
      if (URL_KEY.test(key) || ACCOUNT_KEY.test(key)) {
        url.searchParams.set(key, REDACTED);
        report?.redacted("query", key);
      }
    }
    return url.toString();
  } catch {
    return redactString(String(value), report);
  }
}

export function redactQueryParameters(parameters, report) {
  return (parameters ?? []).map(({ name, value }) => {
    if (URL_KEY.test(name) || ACCOUNT_KEY.test(name)) {
      report?.redacted("query", name);
      return { name, value: REDACTED };
    }
    return { name, value: redactString(String(value), report) };
  });
}

/** Redacts sensitive values in an `application/x-www-form-urlencoded` body. */
export function redactFormBody(text, report) {
  const parameters = new URLSearchParams(String(text));
  let changed = false;
  for (const [name, value] of [...parameters.entries()]) {
    if (!keepBodyValue(name) && value !== "" && value !== REDACTED) {
      parameters.set(name, REDACTED);
      report?.redacted("form", name);
      changed = true;
    }
  }
  return changed ? parameters.toString() : String(text);
}

/** Redacts sensitive fields of a JSON body; returns null when it is not JSON. */
function redactJsonBody(text, report) {
  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch {
    return null;
  }
  const walk = (value, key = "") => {
    if (key && !keepBodyValue(key) && (typeof value === "string" || typeof value === "number") && value !== "") {
      report?.redacted("json-body", key);
      return REDACTED;
    }
    if (Array.isArray(value)) return value.map((item) => walk(item));
    if (value && typeof value === "object") {
      return Object.fromEntries(Object.entries(value).map(([childKey, child]) => [childKey, walk(child, childKey)]));
    }
    return typeof value === "string" ? redactString(value, report) : value;
  };
  return JSON.stringify(walk(parsed));
}

/** Redacts sensitive parts of a `multipart/form-data` body. */
function redactMultipartBody(text, report) {
  return text.replace(
    /(Content-Disposition:[^\r\n]*\bname="([^"]*)"[^\r\n]*\r?\n(?:[^\r\n]+\r?\n)*\r?\n)([^\r\n]*)/gi,
    (whole, head, name, value) => {
      if (keepBodyValue(name) || value === "" || value === REDACTED) return whole;
      report?.redacted("multipart", name);
      return `${head}${REDACTED}`;
    },
  );
}

/** Redacts a HAR request body field by field (form, JSON, or multipart). */
export function redactPostData(postData, report) {
  if (!postData || typeof postData.text !== "string") return postData;
  const mimeType = postData.mimeType ?? "";
  const text = postData.text;
  let redacted;
  if (/multipart\/form-data/i.test(mimeType)) {
    redacted = redactMultipartBody(text, report);
  } else if (/json/i.test(mimeType) || /^\s*[[{]/.test(text)) {
    redacted = redactJsonBody(text, report);
  }
  if (redacted == null) {
    const form = /application\/x-www-form-urlencoded/i.test(mimeType)
      || /^[^\s=&]+=[^\s]*(?:&[^\s=&]+=[^\s]*)*$/.test(text);
    redacted = form ? redactFormBody(text, report) : redactString(text, report);
  }
  return { ...postData, text: redacted };
}

export function redactHtml(html, report) {
  return redactString(String(html), report).replace(/<input\b[^>]*>/gi, (input) => {
    const sensitive = /\btype\s*=\s*["']?password\b/i.test(input)
      || /\b(?:name|id)\s*=\s*["'][^"']*(?:pass|token|secret|code|auth|session)[^"']*["']/i.test(input);
    if (!sensitive) return input;
    const next = input.replace(/\bvalue\s*=\s*(["'])[^"']*\1/i, `value="${REDACTED}"`);
    if (next !== input) report?.redacted("html-input", "value");
    return next;
  });
}

export function redactValue(value, report, key = "") {
  if (typeof value === "string" && /url$/i.test(key)) return redactUrl(value, report);
  if (SENSITIVE_KEY.test(key) || ACCOUNT_KEY.test(key)) {
    report?.redacted("json", key);
    return REDACTED;
  }
  if (Array.isArray(value)) return value.map((item) => redactValue(item, report));
  if (value && typeof value === "object") {
    if ("name" in value && "value" in value && ("domain" in value || "expires" in value)) {
      report?.redacted("cookie", String(value.name));
      return Object.fromEntries(
        Object.entries(value).map(([childKey, child]) => [
          childKey,
          childKey === "value"
            ? REDACTED
            : childKey === "name"
              ? redactCookieName(String(child), report)
              : redactValue(child, report, childKey),
        ]),
      );
    }
    return Object.fromEntries(
      Object.entries(value).map(([childKey, child]) => [childKey, redactValue(child, report, childKey)]),
    );
  }
  return typeof value === "string" ? redactString(value, report) : value;
}

// Some sites name cookies after the account (`is_member_4013944_...`); a
// separated run of five or more digits is treated as an account number.
function redactCookieName(name, report) {
  const redacted = name.replace(/(?<=^|[_.-])\d{5,}(?=$|[_.-])/g, REDACTED);
  if (redacted !== name) report?.redacted("cookie-name", "account number");
  return redacted;
}

export function redactString(value, report) {
  let output = String(value);
  const patterns = [
    [/\bBearer\s+[A-Za-z0-9._~+\/-]+=*/gi, "Bearer [REDACTED]"],
    [/\b(Basic)\s+[A-Za-z0-9+/]+=*/gi, "$1 [REDACTED]"],
    [/(["']?(?:password|passwd|secret|token|api[-_]?key|authorization|cookie)["']?\s*[:=]\s*["']?)[^\s,"';&<]+/gi, "$1[REDACTED]"],
    [/\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\b/g, REDACTED],
    // One-time download or form nonces in links, also URL-encoded inside
    // other URLs (`nonce%3D...`).
    [/(\bnonce=)(?!\[REDACTED\]|%5BREDACTED%5D)[^&\s"'<>]+/gi, "$1[REDACTED]"],
    [/((?<![A-Za-z])nonce%3D)(?!%5BREDACTED%5D)[^%&\s"'<>]+(?:%7C[^%&\s"'<>]+)*/gi, "$1%5BREDACTED%5D"],
    // Gnuboard member links: showSideView(this, id, nick, email, homepage),
    // profile images named after the member ID, and member-ID searches.
    [/showSideView\(this,\s*'[^']*',\s*'[^']*',\s*'[^']*',\s*'[^']*'\)/g, "showSideView(this, '[REDACTED]', '[REDACTED]', '[REDACTED]', '[REDACTED]')"],
    [/(member_image\/)[^/"'\s<>]+\/[^."'\s<>]+(\.[a-z]+)/gi, "$1[REDACTED]$2"],
    [/(sfl=mb_id[^&"'\s<>]*(?:&amp;|&)stx=)[^&"'\s<>]+/gi, "$1[REDACTED]"],
    // Account numbers assigned in page scripts (Novelpia's `const mem_no = ...`).
    [ACCOUNT_ASSIGNMENT, "$1[REDACTED]"],
  ];
  for (const [pattern, replacement] of patterns) {
    const before = output;
    output = output.replace(pattern, replacement);
    if (before !== output) report?.redacted("text", pattern.source);
  }
  return output;
}

export function scanSanitizedText(text) {
  const findings = [];
  const patterns = [
    ["bearer", /\bBearer\s+(?!\[REDACTED\])[A-Za-z0-9._~+\/-]{6,}/i],
    ["basic", /\bBasic\s+(?!\[REDACTED\])[A-Za-z0-9+/]{8,}=*/i],
    ["sensitive-assignment", new RegExp(`(?:password|secret|token|authorization|cookie)\\s*[:=]\\s*(?!["']?${MARKER})["']?[^\\s,"']{4,}`, "i")],
    ["password-input", /<input\b[^>]*(?:type=["']?password|name=["'][^"']*pass)[^>]*value=["'](?!\[REDACTED\])[^"']+/i],
    ["jwt", /\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\b/],
    ["captcha-response", CAPTCHA_RESPONSE],
    ["nonce", /(?<![A-Za-z])nonce(?:=|%3D)(?!\[REDACTED\]|%5BREDACTED%5D)[^&\s"'<>]{6,}/i],
    ["account-number", new RegExp(ACCOUNT_ASSIGNMENT.source, "i")],
  ];
  for (const [name, pattern] of patterns) if (pattern.test(text)) findings.push(name);
  return findings;
}

export function createRedactionReport() {
  const counts = {};
  return {
    redacted(kind) {
      counts[kind] = (counts[kind] ?? 0) + 1;
    },
    snapshot(findings = []) {
      return {
        redactedCounts: { ...counts },
        sanitizedScanFindings: findings,
        readyForGit: findings.length === 0,
      };
    },
  };
}
