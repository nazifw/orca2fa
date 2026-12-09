// Content script -> yerel orca2fa ana bilgisayarı (native messaging) köprüsü.
// Alan adı sayfadan DEĞİL, tarayıcının verdiği sender.url'den alınır.
const HOST = "com.orca2fa.host";

chrome.runtime.onMessage.addListener((msg, sender, reply) => {
  if (msg?.op !== "codes" || !sender.url) return;
  let hostname;
  try {
    const u = new URL(sender.url);
    if (u.protocol !== "https:") return reply({ ok: false, error: "https değil" });
    hostname = u.hostname;
  } catch {
    return reply({ ok: false, error: "geçersiz url" });
  }
  chrome.runtime.sendNativeMessage(HOST, { op: "codes", host: hostname }, (res) => {
    if (chrome.runtime.lastError) reply({ ok: false, error: chrome.runtime.lastError.message });
    else reply(res);
  });
  return true; // async yanıt
});
