"""Small synthetic documents for the full HTTPS browser check. No user data."""

import os
import shutil
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PACKAGE = "http://schemas.openxmlformats.org/package/2006"
BASE = "http://schemas.openxmlformats.org"
P = BASE + "/presentationml/2006/main"
A = BASE + "/drawingml/2006/main"
X = BASE + "/spreadsheetml/2006/main"
W = BASE + "/wordprocessingml/2006/main"


def rels(*targets):
    return f'<Relationships xmlns="{PACKAGE}/relationships">' + "".join(
        f'<Relationship Id="rId{i}" Type="{OFFICE}/{kind}" Target="{name}"/>'
        for i, (kind, name) in enumerate(targets, 1)
    ) + "</Relationships>"


def package(path, kind, main, files):
    types = (
        f'<Types xmlns="{PACKAGE}/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
    )
    with ZipFile(path, "w", compression=ZIP_DEFLATED) as out:
        out.writestr("_rels/.rels", rels(("officeDocument", main)))
        for name, (content, data) in files.items():
            if content:
                types += f'<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-officedocument.{kind}.{content}+xml"/>'
            out.writestr(name, data)
        out.writestr("[Content_Types].xml", types + "</Types>")


def examples(project):
    # Also exercise the same check against locally authored copies of these samples.
    folder = os.environ.get("MIY_CODEX_TEST_DOCS")
    if folder:
        for name in ("brief.pptx", "regions.xlsx", "quarter.docx"):
            shutil.copyfile(Path(folder) / name, project / name)
        return
    package(project / "quarter.docx", "wordprocessingml", "word/document.xml", {
        "word/document.xml": ("document.main",
            f'<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>MIY quarterly review</w:t></w:r></w:p>'
            '<w:p><w:r><w:br w:type="page"/><w:t>Next steps</w:t></w:r></w:p></w:body></w:document>'),
    })
    data = [
        ["지역", "1분기", "2분기", "합계"], ["서울", 120, 190, 310],
        ["대전", 105, 148, 253], ["인천", 88, 110, 198],
        ["부산", 185, 154, 339], ["광주", 65, 119, 184],
    ]
    rows = ""
    for n, row in enumerate(data, 1):
        rows += f'<row r="{n}">'
        for col, value in zip("ABCD", row, strict=True):
            ref = col + str(n)
            formula = "<f>B2+C2</f>" if ref == "D2" else ""
            if isinstance(value, str):
                rows += f'<c r="{ref}" t="inlineStr"><is><t>{value}</t></is></c>'
            else:
                rows += f'<c r="{ref}">{formula}<v>{value}</v></c>'
        rows += "</row>"
    sheets = f'<worksheet xmlns="{X}"><sheetData>{rows}</sheetData></worksheet>'
    package(project / "regions.xlsx", "spreadsheetml", "xl/workbook.xml", {
        "xl/workbook.xml": ("sheet.main",
            f'<workbook xmlns="{X}" xmlns:r="{OFFICE}"><sheets>'
            '<sheet name="분기 실적" sheetId="1" r:id="rId1"/>'
            '<sheet name="다음 목표" sheetId="2" r:id="rId2"/>'
            '<sheet name="비공개" sheetId="3" state="hidden" r:id="rId3"/></sheets></workbook>'),
        "xl/_rels/workbook.xml.rels": (None, rels(*[("worksheet", f"worksheets/sheet{i}.xml") for i in range(1, 4)])),
        **{f"xl/worksheets/sheet{i}.xml": ("worksheet", sheets) for i in range(1, 4)},
    })
    slides = [
        ("Work in one place", "현황과 목표를 설명합니다."),
        ("Quarterly review", "수치를 확인하고 다음 단계로 이동합니다."),
        ("Next steps", "다음 분기 일정을 검토합니다."),
    ]
    parts = {
        "ppt/presentation.xml": ("presentation.main",
            f'<p:presentation xmlns:p="{P}" xmlns:r="{OFFICE}"><p:sldIdLst>'
            + "".join(f'<p:sldId id="{255+n}" r:id="rId{n}"/>' for n in range(1, 4))
            + '</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/>'
              '<p:notesSz cx="6858000" cy="9144000"/></p:presentation>'),
        "ppt/_rels/presentation.xml.rels": (None, rels(*[("slide", f"slides/slide{n}.xml") for n in range(1, 4)])),
    }
    for n, (title, note) in enumerate(slides, 1):
        for key, tag, location, text in [
            ("slide", "sld", "slides/slide", title), ("notesSlide", "notes", "notesSlides/notesSlide", note),
        ]:
            ph = '<p:ph type="body"/>' if tag == "notes" else ""
            parts[f"ppt/{location}{n}.xml"] = (key,
                f'<p:{tag} xmlns:p="{P}" xmlns:a="{A}"><p:cSld><p:spTree>'
                '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
                '<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr txBox="1"/>'
                f'<p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="600000" y="900000"/>'
                '<a:ext cx="10000000" cy="3000000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>'
                '</p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz="3600"/>'
                f'<a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:{tag}>')
        parts[f"ppt/slides/_rels/slide{n}.xml.rels"] = (None, rels(("notesSlide", f"../notesSlides/notesSlide{n}.xml")))
    package(project / "brief.pptx", "presentationml", "ppt/presentation.xml", parts)


def add_desktop_turn(console, room, project, thread):
    examples(project)
    source = "/mnt/data/review.csv"
    files = console.files(room)
    for i in range(2):
        name = "V" + str(i + 1)
        console.event(room, "user", {"text": "분기 자료를 확인해 주세요."}, turn=name, thread=thread)
        file = files.store("review.csv", [f"item,units\nA,{i+1}\nB,20\n=1+1,3\n  +4,5".encode()])
        console.event(room, "assistant", {"phase":"final_answer", "text": "[기록](sandbox:/mnt/data/review.csv)",
            "files":[dict(file, source=source)]}, turn=name, thread=thread)
        console.event(room, "turn", {"status": "completed"}, turn=name, thread=thread)
    console.event(room, "user", {"text": "지역별 실적과 분기 발표 자료를 준비해 주세요."}, turn="A", thread=thread)
    console.item(room, {"type": "webSearch", "id": "web", "action": {"type":"openPage", "url":"https://example.invalid/data"}}, "A", thread)
    text = r"""## 분기별 검토 자료

[발표 자료](./brief.pptx) · [지역별 실적](./regions.xlsx) · [요약 문서](./quarter.docx) · [지표 정의](https://example.invalid/summary)

| 지역 | 목표 | 달성 |
| --- | ---: | ---: |
| 서울 | 300 | 310 |
| 인천 | 250 | 198 |
| 부산 | 290 | 339 |

증가율은 $r = \frac{b-a}{a}$ 입니다.

~~~mermaid
graph LR
    A[Collect] --> B[Review]
    B --> C[Share]
~~~

~~~tsx
import React, { useState } from "react";
export default function App() {
  const [n, setN] = useState<number>(0);
  return <button onClick={() => setN(n + 1)}>Count {n}</button>;
}
~~~

~~~svg
<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><circle cx="100" cy="50" r="45" fill="green"/></svg>
~~~

~~~vega-lite
{"width":400,"height":220,"data":{"values":[{"도시":"서울","건수":310},{"도시":"부산","건수":339}]},"mark":{"type":"bar","tooltip":true},"encoding":{"x":{"field":"도시","type":"nominal"},"y":{"field":"건수","type":"quantitative"}}}
~~~

~~~vega
{"width":320,"height":150,"marks":[{"type":"rect","encode":{"enter":{"fill":{"value":"#078059"},"x":{"value":15},"y":{"value":10},"width":{"value":130},"height":{"value":86}}}}]}
~~~

~~~python
print("demo")
~~~
"""
    console.item(room, {"type":"agentMessage", "phase":"final_answer", "id":"documents", "text":text}, "A", thread)
    console.event(room, "turn", {"status":"completed"}, turn="A", thread=thread)
