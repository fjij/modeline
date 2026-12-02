// Moves what an app keeps in this browser to a file and back, to carry it to another browser or address.
// A token stays behind. As in web.rs, a demo keeps its things apart, under "demo.".
const kept = (app) => (new URLSearchParams(location.search).has('demo') ? 'demo.' : '') + app + '.';
const secret = (key) => key.endsWith('token');

window.exportData = (app) => {
  const prefix = kept(app);
  const mine = Object.entries(localStorage).filter(([key]) => key.startsWith(prefix) && !secret(key));
  const data = Object.fromEntries(mine.map(([key, value]) => [key.slice(prefix.length), value]));
  const link = document.createElement('a');
  link.href = URL.createObjectURL(new Blob([JSON.stringify({ app, data }, null, 2)], { type: 'application/json' }));
  link.download = app + '-data.json';
  link.click();
  URL.revokeObjectURL(link.href);
};

window.importData = (app) => {
  const input = document.createElement('input');
  input.type = 'file';
  input.accept = '.json,application/json';
  input.onchange = async () => {
    const file = await input.files[0].text().then(JSON.parse).catch(() => ({}));
    if (file.app !== app || typeof file.data !== 'object') return alert("That file isn't this app's data.");
    if (!confirm("Replace this app's data in this browser with the file's?")) return;
    const prefix = kept(app);
    for (const key of Object.keys(localStorage)) if (key.startsWith(prefix) && !secret(key)) localStorage.removeItem(key);
    for (const [key, value] of Object.entries(file.data)) if (!secret(key)) localStorage.setItem(prefix + key, String(value));
    location.reload();
  };
  input.click();
};
