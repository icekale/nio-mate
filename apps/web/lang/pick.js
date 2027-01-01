/* 打开页面时先选好语言。英文的译文要在页面程序之前读完，所以这里是普通脚本，由 document.write 接着载入；
   中文界面不下载译文。选择存在这台设备上，没选过时跟随系统：系统语言不是中文的，一律用英文。 */
(function () {
  var choice;
  try { choice = localStorage.getItem('nio-lang'); } catch (e) { /* 读不到就跟随系统 */ }
  if (choice !== 'zh' && choice !== 'en') choice = /^zh\b/i.test(navigator.language) ? 'zh' : 'en';
  document.documentElement.lang = choice === 'en' ? 'en' : 'zh-CN';
  if (choice === 'en') document.write('<script src="/lang/en.js"><\/script>');
})();
