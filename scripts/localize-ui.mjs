import fs from 'node:fs';
import {parse} from '@babel/parser';
import traverseModule from '@babel/traverse';
import generateModule from '@babel/generator';
import * as b from '@babel/types';
const traverse=traverseModule.default??traverseModule;
const generate=generateModule.default??generateModule;
const collected=new Set();
const translate=(value)=>{collected.add(value.trim());return b.callExpression(b.identifier('t'),[b.stringLiteral(value)]);};
for(const name of ['App.tsx','Pages.tsx','Waveform.tsx']){
  const path=`src/${name}`;const source=fs.readFileSync(path,'utf8');const ast=parse(source,{sourceType:'module',plugins:['typescript','jsx']});
  traverse(ast,{
    JSXText(p){const value=p.node.value.replace(/\s+/g,' ');if(value.trim()&&/[A-Za-z]/.test(value)){p.replaceWith(b.jsxExpressionContainer(translate(value)));p.skip();}},
    JSXAttribute(p){if(!b.isJSXIdentifier(p.node.name)||!['aria-label','placeholder','title','label'].includes(p.node.name.name)||!b.isStringLiteral(p.node.value))return;const value=p.node.value.value;if(/[A-Za-z]/.test(value))p.node.value=b.jsxExpressionContainer(translate(value));},
    ConditionalExpression(p){if(!p.findParent(a=>a.isJSXExpressionContainer()))return;for(const key of ['consequent','alternate']){const node=p.node[key];if(b.isStringLiteral(node)&&/[A-Z]|[a-z]+ [a-z]+/.test(node.value)){p.node[key]=translate(node.value);}}},
    JSXExpressionContainer(p){const expr=p.node.expression;if(b.isStringLiteral(expr)&&/[A-Za-z]/.test(expr.value)){p.node.expression=translate(expr.value);}},
  });
  ast.program.body.unshift(b.importDeclaration([b.importSpecifier(b.identifier('t'),b.identifier('t'))],b.stringLiteral('./i18n')));
  fs.writeFileSync(path,generate(ast,{retainLines:false,comments:true}).code+'\n');
}
fs.writeFileSync('artifacts/translation-keys.json',JSON.stringify([...collected].filter(Boolean).sort(),null,2));
console.log(`Localized ${collected.size} UI strings`);
