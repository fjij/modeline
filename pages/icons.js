// Draws the icons: a colon in the app's colour, then its letter. Writes each app's icon.svg, the PNGs an
// installed app needs, and mark.svg: its name
// written the same way with no background, for inside a page. Needs playwright-core and Chromium, found the way the browser tests find them. Usage: node pages/icons.js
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
  e: 'M312 12Q250 12 202-7Q154-26 122-61Q89-96 72-145Q55-195 55-257Q55-320 73-370Q90-420 122-455Q154-490 200-509Q245-528 302-528Q358-528 403-509Q448-491 480-457Q511-423 528-375Q545-327 545-269L545-227L183-227L183-214Q183-158 218-123Q253-89 316-89Q364-89 399-108Q433-128 456-160L529-87Q501-46 448-17Q394 12 312 12M303-434Q249-434 216-400Q183-366 183-310L183-303L417-303L417-312Q417-368 387-401Q356-434 303-434',
  v: 'M377 0L223 0L38-516L172-516L241-297L299-107L306-107L364-297L433-516L562-516',
  i: 'M332-596Q287-596 269-615Q250-634 250-661L250-685Q250-712 269-731Q287-750 332-750Q377-750 396-731Q414-712 414-685L414-661Q414-634 396-615Q377-596 332-596M98 0L98-101L268-101L268-415L98-415L98-516L396-516L396-101L554-101L554 0',
  w: 'M80 0L14-516L121-516L165-90L174-90L244-516L361-516L430-90L439-90L484-516L586-516L520 0L365 0L305-379L296-379L235 0',
  a: 'M565 0L490 0Q443 0 418-23Q392-47 387-89L382-89Q368-41 327-14Q286 12 226 12Q148 12 102-29Q56-70 56-143Q56-299 285-299L376-299L376-333Q376-382 352-407Q328-432 274-432Q225-432 195-413Q165-394 144-364L71-426Q95-469 149-498Q202-528 287-528Q389-528 447-480Q504-433 504-339L504-96L565-96L565 0M269-76Q315-76 346-97Q376-119 376-156L376-225L288-225Q183-225 183-159L183-139Q183-108 206-92Q229-76 269-76',
  n: 'M203 0L75 0L75-516L203-516L203-425L208-425Q225-467 261-497Q296-528 359-528Q435-528 483-477Q530-427 530-333L530 0L402 0L402-315Q402-427 305-427Q285-427 267-422Q249-417 235-406Q220-396 212-381Q203-366 203-345',
  b: 'M69 0L69-740L197-740L197-425L204-425Q225-472 262-500Q298-528 358-528Q402-528 439-511Q475-495 501-461Q527-428 541-377Q555-326 555-258Q555-190 541-139Q527-88 501-54Q475-21 439-4Q402 12 358 12Q298 12 262-16Q225-44 204-91L197-91L197 0L69 0M304-90Q360-90 391-124Q421-158 421-217L421-299Q421-358 391-392Q360-426 304-426Q260-426 229-404Q197-383 197-339L197-177Q197-133 229-111Q260-90 304-90',
  o: 'M300 12Q241 12 195-7Q148-26 116-61Q83-96 66-146Q48-196 48-258Q48-320 66-370Q83-420 116-455Q148-490 195-509Q241-528 300-528Q358-528 405-509Q452-490 485-455Q517-420 535-370Q552-320 552-258Q552-196 535-146Q517-96 485-61Q452-26 405-7Q358 12 300 12M300-86Q355-86 387-119Q419-153 419-218L419-298Q419-363 387-396Q355-430 300-430Q245-430 213-396Q181-363 181-298L181-218Q181-153 213-119Q245-86 300-86',
  d: 'M403 0L403-91L396-91Q375-44 339-16Q302 12 242 12Q198 12 162-4Q125-21 99-54Q73-88 59-139Q45-190 45-258Q45-394 99-461Q153-528 242-528Q302-528 339-500Q375-472 396-425L403-425L403-740L531-740L531 0L403 0M296-90Q318-90 338-95Q357-101 372-111Q386-122 395-138Q403-155 403-177L403-339Q403-361 395-377Q386-394 372-404Q357-415 338-420Q318-426 296-426Q240-426 210-392Q179-358 179-299L179-217Q179-158 210-124Q240-90 296-90',
  l: 'M72 0L72-101L236-101L236-639L72-639L72-740L364-740L364-101L529-101L529 0',
};
// Where each icon goes, the name it starts and its colour. A name that could be misread is split in two:
// its letters from `split` on take the colour too, as class "second" for a page to restyle. Only installable apps get PNGs.
const ICONS = [
  { dir: 'pages', name: 'modeline', colour: '#c59cff', split: 4 },
  { dir: 'apps/review', name: 'review', colour: '#3ecf6e', pngs: true },
  { dir: 'apps/kanban', name: 'kanban', colour: '#5ea2ff', pngs: true },
  { dir: 'apps/jira', name: 'jira', colour: '#f5b83d' },
];

const glyph = (ch, x, fill) => `<path transform="translate(${x} 344) scale(0.26)" fill="${fill}" d="${GLYPH[ch]}"/>`;

// The colon and the whole name, cut close. The name takes the colour of the text around it.
const mark = ({ name, colour, split = name.length }) => {
  const letters = [...name].map((ch, i) => glyph(ch, 256 + 156 * i, i < split ? 'currentColor' : `${colour}" class="second`)).join('');
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="150 148 ${108 + 156 * name.length} 250" role="img" aria-label="${name}">${glyph(':', 100, colour)}${letters}</svg>\n`;
};

// `corner` rounds the background; a maskable icon has none, since the platform cuts its own shape out of it.
function svg({ name, colour }, corner = 112) {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512"><rect width="512" height="512" rx="${corner}" fill="#1f2330"/>${glyph(':', 100, colour)}${glyph(name[0], 256, '#e7e9ee')}</svg>\n`;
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
