// 2FA kodu alanını algılar ve yalnızca alan adı kayıtlı bir hesapla eşleşirse doldurur.
(() => {
  const NAME_RE = /otp|totp|2fa|mfa|verif|authenticator|one[-_ ]?time|security[-_ ]?code|auth[-_ ]?code|pin|token|kod|code/i;
  const SKIP_TYPES = new Set(["hidden", "password", "email", "checkbox", "radio", "submit", "button", "file", "image", "search", "url", "tel"]);
  let busy = false;
  let done = new WeakSet();

  const visible = (el) => {
    const r = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    return r.width > 0 && r.height > 0 && s.visibility !== "hidden" && s.display !== "none";
  };

  function isOtpInput(el) {
    if (el.tagName !== "INPUT" || el.disabled || el.readOnly || !visible(el)) return false;
    if (SKIP_TYPES.has((el.type || "text").toLowerCase())) return false;
    if ((el.autocomplete || "").toLowerCase() === "one-time-code") return true;
    if (el.maxLength === 1 && digitBoxes(el)) return true; // 6+ tek haneli kutu
    const hay = [el.name, el.id, el.placeholder, el.getAttribute("aria-label"), el.getAttribute("data-testid")].join(" ");
    const len = el.maxLength > 0 ? el.maxLength : 0;
    return NAME_RE.test(hay) && (len === 0 || len <= 8) && (el.inputMode === "numeric" || /otp|2fa|mfa|authenticator|verif|one|totp|code|kod/i.test(hay));
  }

  function setValue(el, v) {
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
    el.focus();
    setter.call(el, v);
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  // Altı ayrı kutu (maxlength=1) olan tasarımlar
  function digitBoxes(first) {
    const form = first.closest("form") || document;
    const boxes = [...form.querySelectorAll("input")].filter((i) => i.maxLength === 1 && visible(i) && !i.disabled);
    return boxes.length >= 6 && boxes.includes(first) ? boxes : null;
  }

  function fill(first, code) {
    const boxes = first.maxLength === 1 ? digitBoxes(first) : null;
    if (boxes) boxes.slice(0, code.length).forEach((b, i) => setValue(b, code[i]));
    else setValue(first, code);
  }

  async function scan() {
    if (busy) return;
    const target = [...document.querySelectorAll("input")].find((el) => !done.has(el) && isOtpInput(el));
    if (!target) return;
    busy = true;
    // aynı alana (ve tek haneli kutu grubunun tamamına) tekrar tekrar yazma
    (target.maxLength === 1 ? digitBoxes(target) || [target] : [target]).forEach((b) => done.add(b));
    try {
      const res = await chrome.runtime.sendMessage({ op: "codes" });
      if (res?.ok && res.codes?.length === 1) fill(target, res.codes[0].code);
      // Birden fazla hesap eşleşirse yanlış kodu girmemek için doldurma; kullanıcı Ctrl+Alt+O kullanır.
    } catch (_) {
      /* eklenti/ana bilgisayar yok: sessizce geç */
    } finally {
      busy = false;
      schedule(); // sayfada başka OTP alanı varsa onu da tara
    }
  }

  // Araç çubuğu penceresinden gelen "doldur" isteği: odaktaki alana, yoksa bu çerçevedeki ilk OTP alanına yazar.
  chrome.runtime.onMessage.addListener((msg, _sender, reply) => {
    if (msg?.op !== "fill" || typeof msg.code !== "string" || !/^\d{4,10}$/.test(msg.code)) return;
    const active = document.activeElement;
    const target = active && active.tagName === "INPUT" && visible(active) ? active
      : [...document.querySelectorAll("input")].find(isOtpInput);
    if (!target) return; // bu çerçevede alan yok; başka çerçeve yanıtlar
    fill(target, msg.code);
    reply({ filled: true });
  });

  let timer;
  const schedule = () => { clearTimeout(timer); timer = setTimeout(scan, 300); };
  new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true });
  schedule();
})();
