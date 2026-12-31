// Run ui-smoke polish first. Then, with Playwright available:
// node scripts/ui-smoke/compare.cjs <path to the workspace prototype>
// Review the resulting PNGs locally. Never publish raw prototype screenshots.
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const root = path.resolve('target/ui-smoke');
const prototype = fs.readFileSync(process.argv[2], 'utf8');
// Replace the entire initializer before the browser sees it. Never copy individual
// titles, commands or paths out of a designer's local sample data.
const start = prototype.indexOf('let WS=');
const end = prototype.indexOf('let next=', start);
if (start < 0 || end < 0 || !prototype.slice(start, end).includes('let SS=')) {
    throw Error('Unexpected prototype; check the fixture boundary before taking screenshots');
}
const mock = String.raw`
let WS=[{id:'g',name:'Graspace',path:'C:\\Demo\\Graspace'}];
const extra=[];
let SS=[
    {id:1,ws:'g',kind:'terminal',title:'Graspace',out:'PS > ',age:'Now'},
    {id:2,ws:'g',kind:'pi',title:'New session',out:'PS > ',age:'Now'}
];
`;
const html = prototype.slice(0, start) + mock + prototype.slice(end);
const scenes = {
    main: 'open(1)', terminal: 'SS.pop();open(1)', ended: 'ses(2).ended=true;open(2)',
    menu: "open(1);document.querySelector('[data-act=menu]').click()",
    new: "open(1);document.querySelector('[data-act=kinds]').click()",
    pinned: 'open(1);pin(2)', active: "view={t:'all'};draw()",
    emptyActive: "SS=[];view={t:'all'};draw()",
};

async function compare() {
    const folder = path.join(root, 'comparison-mock');
    fs.mkdirSync(folder, { recursive: true });
    const browser = await chromium.launch({headless:true, executablePath:process.env.CHROMIUM_PATH});
    try {
        const page = await browser.newPage({viewport:{width:1308,height:870}, reducedMotion:'reduce', offline:true});
        const pair = await browser.newPage({viewport:{width:2592,height:862}, offline:true});
        for (const [name, setup] of Object.entries(scenes)) {
            const file = `polish/${name}`;
            const actual = fs.readFileSync(path.join(root, file+'.png'));
            await page.goto('about:blank');
            await page.setContent(html);
            await page.evaluate(setup);
            const reference = await page.locator('#win').screenshot({animations:'disabled'});
            await pair.setContent(`<style>body{margin:10px;background:#25272b;color:white;display:flex;gap:12px;font:16px/40px system-ui}img{display:block;width:1280px;height:800px;object-fit:contain}</style>` +
                [reference,actual].map((png,i)=>`<div>${i?'Graspace · hidden fixture':'Prototype · mock data'} · ${name}<img src="data:image/png;base64,${png.toString('base64')}"></div>`).join(''));
            await pair.screenshot({path:path.join(folder,name+'.png')});
        }
    } finally {
        await browser.close();
    }
}
compare().catch(err=>{console.error(err);process.exitCode=1});
