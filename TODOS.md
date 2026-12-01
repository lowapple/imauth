# TODOS

## 브라우저 / 로그인 수명 주기

### CI에서 실제 CDP 재연결 테스트의 ignore 풀기

**우선순위:** P1

`crates/imauth-core/src/adapters/chromiumoxide/browser_factory.rs`의
`real_cdp_reconnect_preserves_owned_target_and_close_removes_it`는
`#[ignore = "requires an isolated real Chromium CDP endpoint"]`로 표시돼 있다.
그래서 재연결과 target 정리 동작, 즉 2026-09-08 병합 전 수정(reconnect-to-close,
detached cleanup)이 거치는 코드 경로를 CI가 막아 주지 못한다. CI 워크플로에
Chromium 서비스를 추가해 이 테스트를 돌리거나, CDP 작업을 가짜로 바꿀 수 있는
어댑터 뒤로 나눠 결정적인 테스트로 이 동작을 검증해야 한다.

**발견:** 2026-09-08 `develop`의 /ship 병합 전 리뷰.

### 뷰어를 로그인 하나에 묶기

**우선순위:** P2

뷰어 URL은 모든 로그인에 같은 고정 `IMAUTH_VIEWER_TOKEN` 하나를 싣고, 프록시는
이를 오래 유지되는 쿠키로 바꾼다. 그래서 앞선 로그인 때 연 뷰어로 같은 브라우저
슬롯의 다음 로그인도 보고 조작할 수 있다(이전 Kasm 뷰어와 같은 동작). 서버가
로그인마다 뷰어 자격 증명을 발급하고(`viewer_url`에 담아), chrome 뷰어는 그
로그인이 진행 중일 때만, 그리고 그 로그인의 탭과 팝업에 대해서만 이를 받아들이며,
로그인이 끝나면 열려 있는 뷰어 WebSocket을 닫아야 한다.

**발견:** 2026-11-30 모바일 뷰어 교차 리뷰(Codex).

## 완료

- **페이지 이동 뒤 Novelpia 로그인 모달 열기** (2026-11-30): 로그인 페이지가 열린 뒤 `Platform::login_page_script`가 `member_login_modal_on()`을 실행한다.
