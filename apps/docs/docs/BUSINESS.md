# 앱 간 조회

번들 0.22.0의 프레임 설명에 남아 있는 `business`와 `businessUpload`는 현재 SDK에서 제거됐다. 화면은 자기 앱의 `runtime.api`를 사용한다. 앱 간 호출은 승인된 서버에서만 한다.

`GET /shared/v1/documents`에서 문서를 찾고 `GET /shared/v1/documents/{item_id}`로 제목과 공간을 확인한다. 자원별 열람 권한과 현재 공개 상태를 확인한다. 원본은 이 앱에 두고 공용 열람은 허용하지 않는다.

[앱 설명](../README.md) · [API 명세](openapi.json) · [공유 API 계약](CONTRACT.md#sharing-an-api)
