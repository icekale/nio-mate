import { t, translatePage } from "/i18n.js";
translatePage();
(function () {
  var CAPTCHA_SCRIPT = "https://cstaticdun.126.net/load.min.js";
  var state = { brand: "", mode: "sms", countdown: 0, captchaId: null, captchaTicket: null };
  var byId = function (id) { return document.getElementById(id); };
  var mobile = byId("mobile");
  var code = byId("code");
  var password = byId("password");
  var notice = byId("notice");
  var error = byId("error");
  var sendButton = byId("send-code");
  var submitButton = byId("submit");

  function showError(message) { error.textContent = message || ""; }
  function showNotice(message) { notice.textContent = message || ""; }

  function setMode(mode) {
    state.mode = mode;
    byId("tab-sms").classList.toggle("active", mode === "sms");
    byId("tab-password").classList.toggle("active", mode === "password");
    byId("code-field").hidden = mode !== "sms";
    byId("password-field").hidden = mode !== "password";
    showError("");
  }

  function cleanMobile() { return mobile.value.replace(/\s/g, ""); }

  function post(path, body) {
    return fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Dash": "1" },
      body: JSON.stringify(body || {})
    }).catch(function () { throw new Error(t`连不上服务器，请检查网络或稍后再试`); }).then(function (res) {
      return res.json().catch(function () { return {}; }).then(function (data) {
        if (!res.ok) throw new Error(data.error || (t`请求失败 (${res.status})`));
        return data;
      });
    });
  }

  function loadCaptchaScript() {
    if (typeof window.initNECaptcha === "function") return Promise.resolve();
    return new Promise(function (resolve, reject) {
      var script = document.createElement("script");
      script.src = CAPTCHA_SCRIPT + "?t=" + Math.floor(Date.now() / 60000);
      script.async = true;
      script.onload = function () { resolve(); };
      script.onerror = function () { reject(new Error(t`验证码组件加载失败，请检查网络`)); };
      document.head.appendChild(script);
    });
  }

  function openCaptcha(captchaId) {
    state.captchaId = captchaId;
    state.captchaTicket = null;
    byId("captcha-error").textContent = "";
    byId("captcha-dialog").hidden = false;
    loadCaptchaScript().then(function () {
      if (typeof window.initNECaptcha !== "function") throw new Error(t`验证码组件加载失败`);
      window.initNECaptcha({
        captchaId: captchaId,
        element: "#captcha-box",
        mode: "embed",
        width: "auto",
        maxWidth: "320px",
        protocol: "https",
        lang: "zh-CN",
        onVerify: function (value, data) {
          var ticket = (value && value.validate) || (data && data.validate);
          if (!ticket) return;
          state.captchaTicket = ticket;
          byId("captcha-dialog").hidden = true;
          sendCode();
        },
        onError: function (err) {
          byId("captcha-error").textContent = (err && err.message) || t`安全验证失败，请重试`;
        }
      }, function () {}, function () {
        byId("captcha-error").textContent = t`验证码组件初始化失败，请稍后重试`;
      });
    }).catch(function (err) {
      byId("captcha-error").textContent = (err && err.message) || t`验证码组件加载失败`;
    });
  }

  function startCountdown() {
    state.countdown = 60;
    sendButton.disabled = true;
    var tick = function () {
      if (state.countdown <= 0) {
        sendButton.disabled = false;
        sendButton.textContent = t`获取验证码`;
        return;
      }
      sendButton.textContent = state.countdown + "s";
      state.countdown -= 1;
      setTimeout(tick, 1000);
    };
    tick();
  }

  function sendCode() {
    var value = cleanMobile();
    if (!/^1\d{10}$/.test(value)) { showError(t`请输入正确的 11 位手机号`); return; }
    showError("");
    sendButton.disabled = true;
    sendButton.textContent = t`发送中…`;
    var captcha = state.captchaTicket && state.captchaId
      ? { id: state.captchaId, ticket: state.captchaTicket, type: "netease" }
      : undefined;
    post("/api/login/code", { brand: state.brand, mobile: value, countryCode: "86", captcha: captcha })
      .then(function (result) {
        if (result.ok) {
          showNotice(result.message || t`验证码已发送，请查收短信`);
          startCountdown();
          return;
        }
        if (result.requireCaptcha && result.captchaId) {
          sendButton.disabled = false;
          sendButton.textContent = t`获取验证码`;
          openCaptcha(result.captchaId);
          return;
        }
        throw new Error(result.message || t`获取验证码失败`);
      })
      .catch(function (err) {
        sendButton.disabled = false;
        sendButton.textContent = t`获取验证码`;
        showError((err && err.message) || t`获取验证码失败`);
      });
  }

  function pollSession(deadline) {
    return fetch("/api/session").catch(function () { throw new Error(t`连不上服务器，请检查网络或稍后再试`); }).then(function (res) { return res.json(); }).then(function (body) {
      var session = body.session;
      var loggedIn = Boolean(session && session.result !== "reauth");
      if (body.phase === "idle") {
        // 可能已经有别的账号登录着，先看这次有没有报错
        if (body.notice) { throw new Error(body.notice); }
        if (loggedIn) { location.replace("/login.html?done=1"); return; }
      }
      if (Date.now() > deadline) throw new Error(t`登录超时，请重试`);
      return new Promise(function (resolve) { setTimeout(resolve, 400); }).then(function () { return pollSession(deadline); });
    });
  }

  document.querySelector(".login-brands").onclick = function (event) {
    var chosen = event.target.dataset.brand;
    if (!chosen) return;
    state.brand = chosen;
    document.querySelectorAll(".login-brands button").forEach(function (button) {
      button.classList.toggle("active", button.dataset.brand === chosen);
      button.setAttribute("aria-checked", String(button.dataset.brand === chosen));
    });
    byId("hint").textContent = t`用手机号和短信验证码登录，蔚来账号也可以用密码。`;
    byId("login-form").hidden = false;
    // 乐道和萤火虫的网页登录只有短信验证码
    byId("modes").hidden = chosen !== "nio";
    if (chosen !== "nio") setMode("sms");
  };
  byId("tab-sms").onclick = function () { setMode("sms"); };
  byId("tab-password").onclick = function () { setMode("password"); };
  sendButton.onclick = sendCode;
  byId("captcha-close").onclick = function () { byId("captcha-dialog").hidden = true; };
  byId("login-form").onsubmit = function (event) {
    event.preventDefault();
    var value = cleanMobile();
    if (!/^1\d{10}$/.test(value)) { showError(t`请输入正确的 11 位手机号`); return; }
    if (state.mode === "sms" && !code.value.trim()) { showError(t`请输入短信验证码`); return; }
    if (state.mode === "password" && !password.value) { showError(t`请输入登录密码`); return; }
    showError("");
    submitButton.disabled = true;
    submitButton.textContent = t`正在登录…`;
    var payload = state.mode === "sms"
      ? { brand: state.brand, mode: "sms", mobile: value, countryCode: "86", code: code.value.trim() }
      : { brand: state.brand, mode: "password", mobile: value, countryCode: "86", password: password.value };
    post("/api/login/native", payload)
      .then(function () { return pollSession(Date.now() + 120000); })
      .catch(function (err) {
        submitButton.disabled = false;
        submitButton.textContent = t`登录`;
        showError((err && err.message) || t`登录失败，请重试`);
      });
  };
})();
