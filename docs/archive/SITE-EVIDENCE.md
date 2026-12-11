# 이전 설치의 검증 자료

특정 설치의 화면 캡처, 운영 스크립트와 서비스 목록은 당시 Git 객체로 보관한다. 기록을 복원하려면 해당 저장소에서 `git cat-file blob <객체 ID>`를 사용한다. 아래 자료는 과거 실행의 증거다. 현재 설치의 검증 결과는 각 릴리스 기록에서 확인한다.

이전 설치의 요약 기록에서 `.invalid` 주소와 예시 앱 이름은 비식별 표기다. 당시 배포·검증의 원본은 Git 객체로 복원할 수 있다.

| 기존 자료 | Git 객체 |
| --- | --- |
| `cli-0.6.2-server-build/browser-validation.json` | `a25c96e320c7697fe305dde02548784533bcbd30` |
| `cli-0.6.2-server-build/linux-handoff-commands.jsonl` | `023d0bf6c7a14afa846f9fcc369f5d51c04f173b` |
| `cli-0.6.2-server-build/linux-handoff-report.json` | `43710cc09ff41dfb01c2f263dd3f05d8ddf93bb2` |
| `cli-0.6.3-linux/deploy.py` | `2193953997cf4f29c04367371986b7f0f99d2506` |
| `cli-0.6.3-linux/deployment.json` | `37c70d97175472f99640c33b2d80563730e53c60` |
| `cli-0.6.3-linux/live-after.json` | `03b88fea0a955fc2abb1223ac5cab59029fb20cf` |
| `cli-0.6.3-linux/live-consumed-request-390px.png` | `c1404966db35f068054e310ffacbd7280990132b` |
| `cli-0.6.3-linux/live-development-login-results.json` | `318ca7765882041ed1b6ced34bb61a6f4f8cdf54` |
| `cli-0.6.3-linux/live-expired-request-390px.png` | `5959ada85250fa4310817093293424afe0499e6a` |
| `cli-0.6.3-linux/live-install-guide-390px.png` | `ed5bcedb1640a720d1889c49b377798cc3ecb917` |
| `cli-0.6.3-linux/live-pending-request-390px.png` | `e01b5f0dbd0ee42a7b260a7966fc2ba97c128696` |
| `cli-0.6.3-linux/public-downloads.log` | `7e1cc83d1203e74f4a3bce7019a3929bbc81b597` |
| `cli-0.6.3-linux/root-commands.jsonl` | `4b83f2e0f3c39f5b3f82d126ae958185241d5f9d` |
| `cli-0.6.3-linux/rust-commands.json` | `be5e0981d06074d9313ab55fbfc9f10acb0c4389` |
| `cli-0.6.3-linux/rust-runtime-final-cleanup.json` | `acd11aaff63dbe68d6802ecf12f9829147e605af` |
| `cli-0.6.3-linux/ui-summary.json` | `d85746482de97efe4df34d4df1784fe65304d7ab` |
| `cli-0.6.3-linux/verify-live.mjs` | `3ad23159948303e24c33714ce2633fb2d6c9efc0` |
| `cli-0.6.3-windows-postdeploy/expired-request.png` | `d0cd6242b517c0d50a5ef6b28bd595903dc6a732` |
| `cli-0.6.3-windows-postdeploy/install-guide-desktop.png` | `cc10f04203c894427d8693ea944b703c5b989069` |
| `core-0.7.0-7d3c66a-linux/check-live.mjs` | `d895cb67a651de3ee1d4e31a79937c6150c6acc2` |
| `core-0.7.0-7d3c66a-linux/deploy.py` | `91cb0e6fb72a8bb819fbae14d5cf6472a5c37f6e` |
| `core-0.7.0-linux/deploy.py` | `e2db1f22185a533f8d2236307831bba0a6355c15` |
| `core-foundation-review-20261106-linux/runtime-cleanup.json` | `639b312dfe3b33526c819774d8685170da577ebe` |
| `core-review-20261104-linux/deploy.py` | `577e91768de99d870825332ce461670a13f4f7ae` |
| `core-review-20261104-linux/ui-postdeploy-smoke.json` | `aeccbc7bd5437305564e9a0193c9794030372b50` |
| `core-review-20261104-linux/ui-postdeploy-smoke.mjs` | `be5d0f711d54c77fecb9cc343ae1d284189a0dab` |
| `core-review-followup-20261105-linux/cleanup.json` | `f2dafdbe3c1eaabcc0ab345e82ede5c9b2fc46ec` |
| `core-runtime-management-20261105-linux/fetch-published-cli.py` | `0cfa805134c6f5dd7560ce1f02f2b38211ff3ce3` |
| `core-runtime-management-20261105-linux/postdeploy-preservation.py` | `1a00fb03d1d438290a15433ad3eee0b7cbaed00a` |
| `core-runtime-management-20261105-linux/ui-postdeploy-smoke.json` | `a2389bacdb9f32884675c310aee05266e08830cf` |
| `core-runtime-management-20261105-linux/ui-postdeploy-smoke.mjs` | `6a60400e68c8e0fd51c7e3706cf84879e491de28` |
| `internal-minimum-security-20261107/check-live-ui-readonly.mjs` | `1e7df7fdfc8196c38832c58638a849a512bbc5bf` |
| `internal-minimum-security-20261107/rollout.py` | `0f96ae85454b98bb18eebde4f8d083693ac16c78` |
| `internal-minimum-security-20261107/settings-transition.py` | `8b5a6ffb508ff7f1e9e975e1fcd45705abc19c2a` |
| `site-0.12.1-2026-11-17-deployment.json` | `6a93d9b2c187c33d438fcb4e9160e387295a17ee` |
| `site-0.13.0-2026-11-18-deployment.json` | `7061d577165b3e97eb34d7902d3a50c8f8bad9d2` |
| `site-reboot-recovery-2026-11-17.json` | `508619e574d3659311131fa9a1788ec9ff54283f` |
| `site-role-addresses-2026-11-17-deployment.json` | `a90459bd749b4f26e70affaf6482edf028cc3a82` |
| `site-subdomains-2026-11-17-deployment.json` | `af6fc9d7b75833a483861773d9388dd15864472b` |
