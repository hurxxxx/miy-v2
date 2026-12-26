# 앱 간 조회

번들 0.22.0의 프레임 설명에 남아 있는 `business`와 `businessUpload`는 현재 SDK에서 제거됐다. 화면은 자기 앱의 `runtime.api`를 사용한다. 앱 간 호출은 승인된 서버에서만 한다.

PMS 서버는 문서의 `/shared/v1/documents`, 화이트보드의 `/shared/v1/boards`와 각 앱의 `/shared/v1/spaces`에 GET을 보낸다. 태스크, 리스트나 공간을 읽을 수 있는지 확인한 뒤 연결된 자원의 식별자만 조회한다. 후보 검색과 연결 추가는 편집자에게만 허용한다. 문서와 화이트보드가 반환한 제목은 저장하지 않는다.

[앱 설명](../README.md) · [API 명세](openapi.json) · [공유 API 계약](CONTRACT.md#sharing-an-api)
