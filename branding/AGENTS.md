# 사이트 브랜딩 작업 안내

사이트별로 수정할 것은 한 폴더의 `brand.json`과 이미지뿐이다. 저장소 루트에서 아래 명령을 실행한다. 최초 서버 연결과 되돌리기는 [설치 안내](../docs/SETUP.md#사이트-브랜딩)를 따른다.

## 작업 순서

1. `pnpm brand path`로 저장소 밖의 대상 폴더를 확인한다. 명령의 `--dir`, 셸의 `MIY_SITE_BRAND_DIR`, 작업본 옆의 `../<작업본 이름>.branding/` 순이다. 여러 사이트를 함께 작업할 때는 사이트마다 별도 폴더를 지정한다. 공용 [예제](example/brand.json)를 직접 편집하지 않는다.
2. 새 폴더만 초기화한다. 이름만 있으면 `pnpm brand init --name "표시 이름"`, 이미지와 색상 예시까지 필요하면 `pnpm brand init --example`을 쓴다. 기존 폴더에서는 요청받은 필드만 변경한다.
3. `name`은 필수다. `shortName`은 48px 앱바용 약칭, `accent`는 `#RRGGBB`, `loginMessage`와 `loginMessageEn`은 한국어와 영어 로그인 문구다. `logo`와 `logoDark`는 밝은 배경과 어두운 배경의 가로 로고, `icon`은 정사각형 탭·앱바 이미지다. 파일명만 적고 같은 폴더에 둔다. 사용하지 않는 예제 이미지와 키를 제거한다.
4. `pnpm brand check`와 `pnpm brand preview`를 실행한다. 생성한 `preview.html`에서 탭·메뉴, 밝은 화면과 어두운 화면, 영어 문구를 확인한다. 확인용 JSON이 필요하면 `pnpm brand build --output /tmp/site-brand-candidate.json`처럼 별도 경로를 쓴다.
5. 로컬 개발 서버와 Vite 미리보기는 기본 폴더의 공개본을 읽는다. 서버 설치는 별도로 연결한다. 대상이 실제 서버와 연결돼 있다면 일반 `pnpm brand build`가 곧 공개 파일 교체다. 반영 요청을 받은 경우 현재 원본과 공개본을 보관한 뒤 `pnpm brand build`, `pnpm brand check --built`를 실행한다. 각 출처의 `/site-brand.json`과 화면에서 새 결과를 확인한다.

모든 입력은 로그인 전에도 보인다. 비공개 정보·인증 설정·도메인·외부 이미지 주소를 넣지 않는다. 생성된 `public/site-brand.json`을 손으로 고치거나 고객별 파일을 공용 Git에 넣지 않는다. 사이트 변경을 위해 웹 소스, 공용 UI, 업무 앱, `miy` 명령·패키지명, `miy_app` 연결, 로그인·권한 코드를 수정할 필요가 없다.

## 코딩 에이전트에 보낼 요청 예시

> 이 설치의 사이트 브랜딩을 준비해 줘. 표시 이름은 ‘예시 업무공간’, 약칭은 ‘예시’, 강조색은 #275AC6이야. 첨부한 가로 로고와 정사각형 아이콘을 사용하고 영어 로그인 문구도 써 줘. branding/AGENTS.md를 따라 검증한 다음 밝은 화면과 어두운 화면이 함께 있는 미리보기 HTML을 보여 줘. 서버에는 아직 반영하지 마.
