// Draws the icons: a colon in the app's colour, then its letter. Writes each app's icon.svg, the PNGs an
// installed app needs, and mark.svg: the same with no background, for inside a page. Needs playwright-core and Chromium, found the way the browser tests find them. Usage: node pages/icons.js
const fs = require('fs');
const path = require('path');
const { chromium } = require('playwright-core');

// Outlines from IBM Plex Mono SemiBold (SIL Open Font License), 1000 units to the em and 600 wide.
const GLYPH = {
  ':': 'M300 11Q248 11 226-11Q204-33 204-65L204-95Q204-127 226-149Q248-171 300-171Q352-171 374-149Q396-127 396-95L396-65Q396-33 374-11Q352 11 300 11M300-344Q248-344 226-366Q204-388 204-420L204-450Q204-482 226-504Q248-526 300-526Q352-526 374-504Q396-482 396-450L396-420Q396-388 374-366Q352-344 300-344',
  r: 'M75 0L75-101L203-101L203-415L75-415L75-516L331-516L331-375L339-375Q346-402 359-427Q371-453 391-472Q410-492 438-504Q466-516 505-516L561-516L561-396L455-396Q397-396 364-362Q331-328 331-275L331-101L469-101L469 0',
  k: 'M77 0L77-740L205-740L205-306L211-306L286-388L413-516L562-516L357-313L584 0L431 0L266-240L205-182L205 0',
  j: 'M95 200L95 99L308 99L308-415L91-415L91-516L436-516L436 60Q436 122 401 161Q366 200 292 200L95 200M373-596Q328-596 310-615Q291-634 291-661L291-685Q291-712 310-731Q328-750 373-750Q418-750 437-731Q455-712 455-685L455-661Q455-634 437-615Q418-596 373-596',
  m: 'M143 0L37 0L37-516L143-516L143-445L149-445Q161-479 184-503Q206-528 247-528Q286-528 309-505Q332-483 339-442L344-442Q357-477 383-502Q408-528 455-528Q512-528 537-487Q562-446 562-366L562 0L457 0L457-351Q457-396 445-414Q432-432 407-432Q384-432 369-417Q353-402 353-371L353 0L247 0L247-351Q247-396 235-414Q223-432 198-432Q174-432 159-417Q143-402 143-371',
};
// Where each icon goes, its letter and its colour. Only installable apps get PNGs.
const ICONS = [
  { dir: 'pages', letter: 'm', colour: '#c59cff' },
  { dir: 'apps/review', letter: 'r', colour: '#3ecf6e', pngs: true },
  { dir: 'apps/kanban', letter: 'k', colour: '#5ea2ff', pngs: true },
  { dir: 'apps/jira', letter: 'j', colour: '#f5b83d' },
];

const glyph = (ch, x, fill) => `<path transform="translate(${x} 344) scale(0.26)" fill="${fill}" d="${GLYPH[ch]}"/>`;

// The colon and letter alone, cut close. The letter takes the colour of the text around it.
const mark = ({ letter, colour }) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="150 148 264 250">${glyph(':', 100, colour)}${glyph(letter, 256, 'currentColor')}</svg>\n`;

// `corner` rounds the background; a maskable icon has none, since the platform cuts its own shape out of it.
function svg({ letter, colour }, corner = 112) {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512"><rect width="512" height="512" rx="${corner}" fill="#1f2330"/>${glyph(':', 100, colour)}${glyph(letter, 256, '#e7e9ee')}</svg>\n`;
}

(async () => {
  const root = path.join(__dirname, '..');
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || `${process.env.HOME}/.cache/ms-playwright/chromium-1076/chrome-linux/chrome` });
  const png = async (file, size, source) => {
    const page = await browser.newPage({ viewport: { width: size, height: size } });
    await page.setContent(`<body style="margin:0">${source.replace('<svg ', `<svg width="${size}" height="${size}" style="display:block" `)}`);
    await page.screenshot({ path: file, omitBackground: true });
    await page.close();
  };
  for (const icon of ICONS) {
    const dir = path.join(root, icon.dir);
    fs.writeFileSync(path.join(dir, 'icon.svg'), svg(icon));
    fs.writeFileSync(path.join(dir, 'mark.svg'), mark(icon));
    if (icon.pngs) {
      await png(path.join(dir, 'icon-192.png'), 192, svg(icon));
      await png(path.join(dir, 'icon-512.png'), 512, svg(icon));
      await png(path.join(dir, 'icon-maskable-512.png'), 512, svg(icon, 0));
    }
  }
  await browser.close();
})();
