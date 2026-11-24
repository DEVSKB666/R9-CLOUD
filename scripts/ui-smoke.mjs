// Local UI checks only; this opens a disposable headless browser against Vite fixtures.
import { mkdir, writeFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE_PATH ? pathToFileURL(process.env.PLAYWRIGHT_MODULE_PATH).href : 'playwright-core');
const browser = await chromium.launch({executablePath:process.env.CHROME_PATH ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',headless:true});
await mkdir('artifacts/ui', { recursive: true });
const results=[];
try {
  for(const width of [1440,1024,760,460]) {
    const page=await browser.newPage({viewport:{width,height:900},deviceScaleFactor:1});
    page.setDefaultTimeout(5000);
    const errors=[];page.on('pageerror', e=>errors.push(String(e)));
    await page.goto('http://127.0.0.1:1420/?preview=1');
    await page.locator('.app').waitFor({state:'visible'});
    if(width<1024){const menu=page.getByRole('button',{name:/เปิดหรือย่อเมนูด้านข้าง/}).first();if(await menu.isVisible())await menu.click();}
    const presets=page.getByRole('button',{name:'พรีเซ็ต',exact:true}).first();
    await presets.click();
    await page.locator(".preset-page").waitFor();
    await page.waitForTimeout(500);
    await page.screenshot({path:`artifacts/ui/presets-${width}.png`,fullPage:true});
    const state=await page.evaluate(()=>({overflow:document.documentElement.scrollWidth>innerWidth,hasPreset:!!document.querySelector('.preset-page'),scrollWidth:document.documentElement.scrollWidth,width:innerWidth}));
    results.push({width,...state,errors});
    if(state.overflow||!state.hasPreset||errors.length)throw new Error(JSON.stringify(results));
    if(width<1024)await page.getByRole('button',{name:'เปิดหรือย่อเมนูด้านข้าง',exact:true}).first().click();
    await page.getByRole('button',{name:'ผู้ดูแลระบบ',exact:true}).first().click();
    await page.getByRole('button',{name:'จัดการคลัง',exact:true}).click();
    await page.locator('.admin-asset-row').first().waitFor();
    await page.screenshot({path:`artifacts/ui/admin-${width}.png`,fullPage:true});
    await page.getByRole('button',{name:'แก้ไข',exact:true}).first().click();
    await page.getByRole('dialog').waitFor();
    await page.getByRole('dialog').evaluate(el=>Promise.all(el.getAnimations().filter(a=>a.effect?.getTiming().iterations!==Infinity).map(a=>a.finished.catch(()=>{}))));
    await page.screenshot({path:`artifacts/ui/editor-${width}.png`,fullPage:true});
    const bounds=await page.getByRole('dialog').boundingBox();
    if(!bounds || bounds.x< -1 || bounds.x+bounds.width>width+1 || errors.length)throw new Error(`Editor overflows at ${width}`);
    results.push({width,admin:true,editorWidth:bounds.width,errors});
    await page.close();
  }
  await writeFile('artifacts/ui/smoke-results.json',JSON.stringify(results,null,2)+'\n');
  console.log(JSON.stringify(results,null,2));
} finally {await browser.close();}
