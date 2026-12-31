// Run ui-smoke polish and recovery first. Then, with Playwright available:
// node scripts/ui-smoke/compare.cjs <path to the approved v3 prototype>
// Review the resulting PNGs locally. Never publish raw prototype screenshots.
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const root = path.resolve('target/ui-smoke');
const prototype = fs.readFileSync(process.argv[2], 'utf8');
// Replace the entire initializer before the browser sees it. Never copy individual
// titles, commands or paths out of a designer's local sample data.
const start = prototype.indexOf('const WS=');
const end = prototype.indexOf('const get=id=>', start);
if (start < 0 || end < 0 || !prototype.slice(start, end).includes('function reset()')) {
    throw Error('Unexpected prototype; check the fixture boundary before taking screenshots');
}
const mock = String.raw`
const WS=['C:\\Demo\\Graspace','C:\\Demo\\Orchard','C:\\Demo\\Kite'];
function reset(){
    let id=0;
    function row(title,fields={}) {
        return {id:++id,kind:'pi',title,custom:false,ws:WS[0],project:null,pinned:false,
            archived:false,status:null,mode:'pi',viaShell:false,draft:'',lines:[],
            at:Date.now()-id*240000,...fields};
    }
    S={sel:1,open:true,collapsed:false,nid:100,def:'pi',notify:true,lastWs:WS[0],
        grp:'unsorted',shut:{},projects:['Orchard','Kite','Demo'],openP:{Orchard:true},
        rename:null,quit:false,page:false,view:'active',q:'',sort:'Updated',pf:null,
        sessions:[
            row('Sort sample colors',{lines:[['me','Sort the demo colors by name.'],['','Amber, blue, green.']]}),
            row('Draw a kite',{project:'Kite',status:'working'}),
            row('生成示例色卡',{status:'blocked',ask:'echo demo'}),
            row('Demo console',{kind:'term',mode:'running',ws:WS[2]}),
            row('绘制水果图标',{pinned:true,ws:WS[1]}),
            row('Count toy blocks',{pinned:true,status:'done'}),
            row('Label the apples',{ws:WS[1],project:'Orchard'}),
            row('Group by color',{ws:WS[1],project:'Orchard',mode:'dormant'}),
            row('Make paper stars',{project:'Demo'}),
            row('Graspace',{kind:'term',mode:'shell'}),
            row('排列示例图形',{mode:'dormant'}),
            row('Sample palette',{mode:'dormant',archived:true})
        ]};
}
`;
const html = prototype.slice(0, start) + mock + prototype.slice(end);
const scenes = {
    main: '', terminal: 'S.sel=10', ended: "get(1).mode='ended'", collapsed: 'S.collapsed=true',
    menu: 'sessionMenu(get(1),240,485)', new: "A.newmenu(document.querySelector('[data-a=newmenu]'))",
    project: 'A.newproject()', search: 'search()', settings: 'settings()',
    light: "document.documentElement.dataset.theme='light'", archive: 'archive(get(2))',
    active: 'S.page=true', archived: "S.page=true;S.view='archived'",
    noResults: "S.page=true;S.q='zzzyyy'", empty: 'S.sessions=[];S.sel=null',
    emptyActive: 'S.sessions=[];S.page=true', emptyArchived: "S.sessions=[];S.page=true;S.view='archived'",
    restart: 'A.reboot()',
};

async function compare() {
    const folder = path.join(root, 'comparison-mock');
    fs.mkdirSync(folder, { recursive: true });
    const browser = await chromium.launch({headless:true, executablePath:process.env.CHROMIUM_PATH});
    try {
        const page = await browser.newPage({viewport:{width:1308,height:870}, reducedMotion:'reduce', offline:true});
        const pair = await browser.newPage({viewport:{width:2592,height:862}, offline:true});
        for (const [name, setup] of Object.entries(scenes)) {
            const file = name === 'restart' ? 'recovery/dormant' : `polish/${name}`;
            const actual = fs.readFileSync(path.join(root, file+'.png'));
            await page.goto('about:blank');
            await page.setContent(html);
            await page.evaluate(`${setup};render()`);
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
