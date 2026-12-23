# Hands, the Dashhands character: sleek candidates built from capsules.
def cap(x1,y1,x2,y2,w,c="#fff",e=""): return f'<path d="M{x1} {y1}L{x2} {y2}" stroke="{c}" stroke-width="{w}" stroke-linecap="round" fill="none" {e}/>'
def grad(i,stops,x1=0,y1=0,x2=1,y2=1):
    n=len(stops)-1
    return f'<linearGradient id="{i}" gradientUnits="userSpaceOnUse" x1="{x1*200}" y1="{y1*200}" x2="{x2*200}" y2="{y2*200}">'+"".join(f'<stop offset="{k/n}" stop-color="{c}"/>' for k,c in enumerate(stops))+'</linearGradient>'
def rad(i,c,o,x,y,r): return f'<radialGradient id="{i}" gradientUnits="userSpaceOnUse" cx="{x}" cy="{y}" r="{r}"><stop offset="0" stop-color="{c}" stop-opacity="{o}"/><stop offset="1" stop-color="{c}" stop-opacity="0"/></radialGradient>'
PALM='<path d="M74 104H166V126Q166 172 124 172H112Q92 172 80 154L74 140Z" fill="#fff"/>'
HAND=cap(87,120,87,38,26)+cap(113.5,116,113.5,86,24)+cap(137.5,116,137.5,92,22)+cap(156,120,156,103,20)+cap(86,146,50,110,24)+PALM
SLIT="".join(cap(x,y,x,120,4,"#000") for x,y in((100.5,76),(126,82),(147.5,90)))
def mask(i,body): return f'<mask id="{i}" maskUnits="userSpaceOnUse" x="-50" y="-50" width="300" height="300">{body}</mask>'
T='transform="rotate(-18 100 105)"'
def bg(i,*s): return grad(i,s),f'<rect width="200" height="200" fill="url(#{i})"/>'
def full(fill): return f'<rect x="-50" y="-50" width="300" height="300" fill="{fill}"/>'
C=[]
# each: name, note, defs, background, mark
d,b=bg("b1","#20232b","#08090c")
C.append(("포인트","군더더기 없이 가리키는 손",d+grad("g1",["#ffffff","#aebcff"],.4,.1,.7,.9)+mask("m1",HAND+SLIT),b,f'<g {T}><g mask="url(#m1)">{full("url(#g1)")}</g></g>'))
bars=[(46,104,84),(73,66,60),(100,50,50),(127,64,60),(154,88,80)]
V="".join(cap(x,y,x,146 if 0<k<4 else 130,19) for k,(x,y,_) in enumerate(bars))
d,b=bg("b2","#5b2bff","#ff4d8d","#ff9a4a")
C.append(("보이스","손가락이 곧 음성 파형",d+mask("m2",V+'<path d="M36.500 128H163.500Q160 180 100 180T36.500 128Z" fill="#fff"/>'+"".join(cap(x,96,x,140,8,"#000") for x in(59.5,86.5,113.5,140.5))),b,f'<g mask="url(#m2)">{full("#fff")}</g>'))
d,b=bg("b3","#0b1030","#1b1147")
g=[(87,120,87,38,28,"#5ee7ff"),(115,122,115,84,27,"#6f8bff"),(140,124,140,92,25,"#b06bff"),(160,128,160,106,21,"#ff6bcb"),(92,150,48,110,27,"#4dffc3")]
C.append(("글래스","빛이 겹치는 유리 손",d,b,f'<g {T} style="isolation:isolate"><path d="M74 118H171V130Q170 176 124 176H112Q88 176 74 146Z" fill="#7a7dff" opacity=".75"/>'+"".join(f'<g style="mix-blend-mode:screen">{cap(*q[:5],q[5],"opacity=.82")}</g>' for q in g)+"".join(cap(q[0]-q[4]*.2,q[3]+1,q[0]-q[4]*.2,q[3]+16,3.5,"#fff",'opacity=".65"') for q in g[:4])+'</g>'))
line="M74 128V44a13 13 0 0 1 26 0V104M100 104V88a12 12 0 0 1 24 0V108M124 108V94a11 11 0 0 1 22 0V112M146 112V104a10 10 0 0 1 20 0V130Q166 174 122 174Q96 174 82 154L46 116a11 11 0 0 1 16-16L74 112"
d,b=bg("b4","#07080c","#0d1018")
C.append(("네온","한 줄로 이은 빛",d+grad("g4",["#19f0ff","#7a5cff","#ff4fa3"],.2,.1,.85,.9)+'<filter id="f4" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="7"/></filter>',b,f'<g {T} fill="none" stroke="url(#g4)" stroke-linejoin="round" stroke-linecap="round"><path d="{line}" stroke-width="10" filter="url(#f4)" opacity=".75"/><path d="{line}" stroke-width="7.500"/></g>'))
d,b=bg("b5","#f4f5f7","#d9dde5")
def grip(s): return f'<g transform="translate(100 0) scale({s} 1) translate(-100 0)">'+"".join(cap(x1,y1,x2,y2,15.5,"url(#g5)") for x1,y1,x2,y2 in((26,76,60,87),(21,95,57,101),(22,114,57,115),(29,132,60,129)))+cap(48,72,72,60,16,"url(#g5)")+'</g>'
C.append(("드라이브","핸들을 잡은 두 손",d+grad("g5",["#ff5a36","#ff2e7e"],0,.3,.4,.7),b,f'<circle cx="100" cy="104" r="61" fill="none" stroke="#14161c" stroke-width="14"/><path d="M58 108H142M100 108V160" stroke="#14161c" stroke-width="12"/><circle cx="100" cy="108" r="17" fill="#14161c"/>{grip(1)}{grip(-1)}'))
d,b=bg("b6","#1a0f3d","#050309")
C.append(("리퀴드","크롬처럼 흐르는 입체 손",d+grad("g6",["#fff3d6","#ff9ad5","#8a6bff","#3cc8ff"],.3,.1,.8,.95)+mask("m6",HAND+SLIT)+rad("r6","#ff6bd6",.55,95,110,95)+'<filter id="f6" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur in="SourceAlpha" stdDeviation="6" result="a"/><feSpecularLighting in="a" surfaceScale="7" specularConstant="1.1" specularExponent="26" lighting-color="#fff" result="s"><fePointLight x="40" y="-40" z="130"/></feSpecularLighting><feComposite in="s" in2="SourceAlpha" operator="in" result="s"/><feMerge><feMergeNode in="SourceGraphic"/><feMergeNode in="s"/></feMerge></filter>',b+full("url(#r6)"),f'<g filter="url(#f6)"><g {T}><g mask="url(#m6)">{full("url(#g6)")}</g></g></g>'))
d,b=bg("b7","#c6ff3d","#5dff9b")
C.append(("컷아웃","형광 위에 검은 손",d+mask("m7",HAND+SLIT),b,f'<g {T}><g mask="url(#m7)">{full("#0b0d10")}</g><circle cx="87" cy="38" r="5.500" fill="#c6ff3d"/></g>'))
d,b=bg("b8","#0f5bff","#0a1f8f")
sw="".join(cap(x1,y,x2,y,w,"url(#g8)") for x1,x2,y,w in((66,168,70,21),(38,150,95,21),(60,146,120,21),(92,136,144,20)))
C.append(("대시","달려 나가는 네 손가락",d+grad("g8",["#6fb1ff","#ffffff"],.15,.5,.6,.5),b,f'<g transform="rotate(-16 100 105)">{sw}{cap(98,45,122,56,20,"#fff")}</g>'))
cards=""
for i,(n,t,defs,back,art) in enumerate(C,1):
    def svg(s,icon,u):
        x=(f'<defs>{defs}<clipPath id="c{i}"><rect width="200" height="200" rx="46"/></clipPath></defs>'+(f'<g clip-path="url(#c{i})">{back}<g transform="translate(14 14) scale(.86)">{art}</g></g>' if icon else art))
        import re
        x=re.sub(r'id="(\w+)"',rf'id="\1{u}"',x); x=re.sub(r'url\(#(\w+)\)',rf'url(#\1{u})',x)
        return f'<svg xmlns="http://www.w3.org/2000/svg" width="{s}" height="{s}" viewBox="0 0 200 200">{x}</svg>'
    open(f"{i}.svg","w",encoding="utf-8").write(svg(512,True,"x"))
    cards+=f'<section>{svg(196,True,f"a{i}")}<h2>{i}. {n}</h2><p>{t}</p><div class="row">{svg(48,True,f"b{i}")}<div class="map">{svg(50,False,f"d{i}")}</div></div></section>'
open("index.html","w",encoding="utf-8").write(f'''<!doctype html><html lang="ko"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Dashhands 시안</title><style>
body{{margin:0;padding:28px;background:#121418;color:#f2f4f8;font-family:"Pretendard","Malgun Gothic",sans-serif}}h1{{font-size:26px;margin:0 0 4px}}body>p{{margin:0 0 22px;color:#9aa3b2}}
main{{display:grid;grid-template-columns:repeat(auto-fit,minmax(230px,1fr));gap:18px;max-width:1100px}}section{{background:#1b1e25;border-radius:18px;padding:20px;text-align:center}}h2{{font-size:18px;margin:12px 0 2px}}section p{{margin:0 0 12px;font-size:14px;color:#9aa3b2}}
.row{{display:flex;gap:12px;align-items:center;justify-content:center}}.map{{width:110px;height:64px;border-radius:10px;display:grid;place-items:center;background:linear-gradient(35deg,transparent 46%,#5b6a80 47% 53%,transparent 54%),linear-gradient(120deg,transparent 60%,#46546a 61% 65%,transparent 66%),#2a3342}}
</style><h1>Dashhands 시안 8개</h1><p>큰 그림은 앱 아이콘, 아래 왼쪽은 작은 아이콘, 오른쪽은 차 화면 지도 위 커서입니다.</p><main>{cards}</main></html>''')
