# Draws the character candidates into one page.
def eyes(x1,x2,y,r=8,c="#1b2233"):
    return "".join(f'<ellipse cx="{x}" cy="{y}" rx="{r}" ry="{r*1.25}" fill="{c}"/><circle cx="{x+r*.3}" cy="{y-r*.45}" r="{r*.35}" fill="#fff"/>' for x in (x1,x2))
def smile(x,y,w=10,c="#1b2233"): return f'<path d="M{x-w} {y}q{w} {w} {w*2} 0" fill="none" stroke="{c}" stroke-width="5" stroke-linecap="round"/>'
C=[
("장갑 손","대신 눌러 주는 손","#1d2a4d",'''
<g stroke="#1b2233" stroke-width="6" stroke-linejoin="round" transform="rotate(-14 100 100)">
<path d="M84 34a13 13 0 0 1 26 0V86h6a12 12 0 0 1 20 5a12 12 0 0 1 17 11V122c0 22-14 34-36 34H100c-15 0-23-7-30-19L50 105a12 12 0 0 1 20-13L84 106z" fill="#fff8ec"/>
<path d="M116 88v18M136 94v14" fill="none" stroke-linecap="round"/>
<rect x="80" y="152" width="62" height="24" rx="9" fill="#ff8a3d"/></g>'''),
("조수석","옆자리에 앉은 의자 친구","#24406b",'''
<path d="M52 178V112q0-26 26-26h44q26 0 26 26v66z" fill="#f4e6cb"/><path d="M82 74h8v18h-8zM110 74h8v18h-8z" fill="#8d97a8"/>
<rect x="58" y="24" width="84" height="56" rx="25" fill="#fff4de"/>'''+eyes(84,116,50)+smile(100,62,7)+'''
<path d="M140 92L58 170" stroke="#ff8a3d" stroke-width="15" stroke-linecap="round"/><rect x="50" y="154" width="24" height="24" rx="6" fill="#c9402f"/>'''),
("끄덕 강아지","대시보드에서 고개 끄덕이는 인형","#2f7f79",'''
<path d="M62 180q-2-52 38-52t38 52z" fill="#c98245"/><path d="M78 180q0-32 22-32t22 32z" fill="#fff0da"/>
<rect x="72" y="124" width="56" height="13" rx="6.500" fill="#e8413c"/><circle cx="100" cy="140" r="8" fill="#ffd04a"/>
<rect x="54" y="32" width="92" height="90" rx="42" fill="#dd9a58"/><path d="M62 44Q34 42 34 78q0 24 14 24t18-30zM138 44q28-2 28 34q0 24-14 24t-18-30z" fill="#8a5229"/>
<ellipse cx="100" cy="97" rx="26" ry="20" fill="#fff0da"/><ellipse cx="100" cy="87" rx="10" ry="7" fill="#1b2233"/>'''+eyes(80,120,69)+smile(100,101,8)+'''
<path d="M22 58q-8 14 0 28M178 58q8 14 0 28" stroke="#fff" stroke-width="5" fill="none" stroke-linecap="round" opacity=".7"/>'''),
("너구리","손재주 좋은 녀석","#5b4a9c",'''
<path d="M48 70L46 28L82 44zM152 70L154 28L118 44z" fill="#6f7686"/><path d="M56 56L55 41L70 48zM144 56L145 41L130 48z" fill="#f3c6c6"/>
<path d="M100 36c42 0 64 28 64 58c0 34-32 56-64 56s-64-22-64-56c0-30 22-58 64-58z" fill="#a9b0bf"/>
<path d="M100 74q18-22 44-10q18 14 16 34q-14 18-36 10q-14-6-24-20q-10 14-24 20q-22 8-36-10q-2-20 16-34q26-12 44 10z" fill="#363d4e"/>
<path d="M100 82c18 18 34 34 24 50q-10 14-24 14t-24-14c-10-16 6-32 24-50z" fill="#fff"/>
<circle cx="72" cy="87" r="13" fill="#fff"/><circle cx="128" cy="87" r="13" fill="#fff"/>'''+eyes(73,127,88,7)+'''<ellipse cx="100" cy="114" rx="9" ry="7" fill="#1b2233"/>'''+smile(100,125,8)+'''
<g fill="#363d4e"><ellipse cx="58" cy="164" rx="20" ry="14"/><ellipse cx="142" cy="164" rx="20" ry="14"/></g>
<g stroke="#a9b0bf" stroke-width="3" stroke-linecap="round"><path d="M50 158v9M58 156v11M66 158v9M134 158v9M142 156v11M150 158v9"/></g>'''),
("꼬마 유령","혼자 움직이는 화면의 정체","#15182b",'''
<path d="M44 168V92a56 56 0 0 1 112 0v76q-9 14-19 0t-19 0t-18 0t-18 0t-19 0t-19 0z" fill="#eef2ff"/>
<ellipse cx="70" cy="112" rx="10" ry="6" fill="#ffb3c4"/><ellipse cx="130" cy="112" rx="10" ry="6" fill="#ffb3c4"/>'''+eyes(82,118,92,9)+'''
<ellipse cx="100" cy="116" rx="7" ry="9" fill="#1b2233"/><path d="M150 112q26-4 30-26" stroke="#eef2ff" stroke-width="17" stroke-linecap="round" fill="none"/>'''),
("러버덕","대시보드에 올려 두는 오리","#2b8fd6",'''
<path d="M36 120q-14-6-12-26q24 6 40 14q36 6 74 4q34 4 32 30q-4 34-66 34q-60 0-68-56z" fill="#ffd23f"/>
<path d="M66 128q24-12 44 4q-8 26-30 22q-14-4-14-26z" fill="#f5b51e"/><circle cx="118" cy="76" r="44" fill="#ffd23f"/>
<path d="M150 72q28-4 34 8q-8 18-36 14z" fill="#ff7a2f"/><path d="M150 84h27" stroke="#c9501a" stroke-width="4" stroke-linecap="round"/>'''+eyes(112,138,66,7)+'''
<path d="M88 62h70" stroke="none"/><path d="M106 32q0-16 14-16q-6 8 4 14z" fill="#ffd23f"/>'''),
("라바콘","길 위의 안내원","#37505c",'''
<rect x="32" y="152" width="136" height="24" rx="10" fill="#e35a1c"/><path d="M84 30q16-14 32 0l32 124H52z" fill="#ff7a2f"/>
<path d="M76 62h48l8 30H68zM60 124h80l7 26H53z" fill="#fff"/><path d="M68 92h64l8 32H60z" fill="#ff7a2f"/>
'''+eyes(85,115,106,7.5)+smile(100,132,9)),
("반딧불이","밤길 지도 위를 나는 불빛","#10223d",'''
<circle cx="100" cy="138" r="52" fill="#d9ff5c" opacity=".16"/><circle cx="100" cy="138" r="40" fill="#d9ff5c" opacity=".25"/>
<g fill="#cfe9ff" opacity=".85"><ellipse cx="52" cy="98" rx="34" ry="17" transform="rotate(24 52 98)"/><ellipse cx="148" cy="98" rx="34" ry="17" transform="rotate(-24 148 98)"/></g>
<path d="M72 104h56q6 62-28 68q-34-6-28-68z" fill="#d9ff5c"/><path d="M74 128q26 9 52 0M80 150q20 8 40 0" stroke="#a7cf2a" stroke-width="5" fill="none"/>
<circle cx="100" cy="76" r="37" fill="#5a4a7a"/><path d="M84 44Q78 24 62 22M116 44q6-20 22-22" stroke="#5a4a7a" stroke-width="6" fill="none" stroke-linecap="round"/><circle cx="61" cy="22" r="7" fill="#d9ff5c"/><circle cx="139" cy="22" r="7" fill="#d9ff5c"/>
<circle cx="86" cy="75" r="13" fill="#fff"/><circle cx="114" cy="75" r="13" fill="#fff"/>'''+eyes(87,113,76,7)+smile(100,94,7,"#fff")),
]
cards=""
for i,(n,d,bg,art) in enumerate(C,1):
    svg=lambda s,b,e="": f'<svg width="{s}" height="{s}" viewBox="0 0 200 200" {e}>'+(f'<rect width="200" height="200" rx="46" fill="{bg}"/><g transform="translate(18 18) scale(.82)">{art}</g>' if b else art)+'</svg>'
    open(f"{i}.svg","w",encoding="utf-8").write(svg(512,True,'xmlns="http://www.w3.org/2000/svg"'))
    cards+=f'<section>{svg(190,True)}<h2>{i}. {n}</h2><p>{d}</p><div class="row">{svg(48,True)}<div class="map">{svg(52,False)}</div></div></section>'
open("index.html","w",encoding="utf-8").write(f'''<!doctype html><html lang="ko"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>캐릭터 후보</title><style>
body{{margin:0;padding:28px;background:#f3f4f6;color:#1b2233;font-family:"Malgun Gothic",sans-serif}}h1{{font-size:24px;margin:0 0 4px}}body>p{{margin:0 0 20px;color:#596274}}
main{{display:grid;grid-template-columns:repeat(auto-fit,minmax(230px,1fr));gap:18px;max-width:1100px}}section{{background:#fff;border-radius:16px;padding:20px;text-align:center}}h2{{font-size:18px;margin:10px 0 2px}}section p{{margin:0 0 12px;font-size:14px;color:#596274}}
.row{{display:flex;gap:12px;align-items:center;justify-content:center}}.map{{width:110px;height:64px;border-radius:10px;display:grid;place-items:center;background:linear-gradient(35deg,transparent 46%,#5b6a80 47% 53%,transparent 54%),linear-gradient(120deg,transparent 60%,#46546a 61% 65%,transparent 66%),#2a3342}}
</style><h1>캐릭터 후보 8개</h1><p>큰 그림은 앱 아이콘, 아래 왼쪽은 작은 아이콘, 오른쪽은 차 화면 지도 위 커서입니다.</p><main>{cards}</main></html>''')
