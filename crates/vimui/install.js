// Opened with ?install in the address, as the front page's install links do: offers a button to install the
// app. A browser shows its install prompt only on a click, so the link alone can't.
if (new URLSearchParams(location.search).has('install')) addEventListener('load', () => {
  const box = document.createElement('div');
  box.id = 'install';
  box.style.cssText = 'position:fixed;inset:0;margin:auto;width:min(22rem,calc(100vw - 2rem));height:fit-content;box-sizing:border-box;padding:1.25rem;font:14px/1.5 system-ui,-apple-system,sans-serif;color:CanvasText;background:Canvas;border:1px solid #8886;border-radius:10px;box-shadow:0 8px 32px #0005';
  box.innerHTML = '<p style="margin-top:0">Install ' + document.title + ' as an app of its own?</p><button>Install</button> <button>Not now</button>';
  const [install, close] = box.querySelectorAll('button');
  close.onclick = () => box.remove();
  install.onclick = () => {
    if (!window.installPrompt) {
      box.firstChild.textContent = 'This browser offers no install prompt here. In Chrome or Edge, use the install icon in the address bar. In Safari, use File → Add to Dock.';
      return install.remove();
    }
    window.installPrompt.prompt();
    window.installPrompt = undefined;
    box.remove();
  };
  document.body.append(box);
});
