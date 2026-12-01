# Changelog

이 프로젝트의 주요 변경 사항을 이 파일에 기록한다.

## [Unreleased]

### 수정
- 노벨피아 로그인이 브라우저에 남은 죽은 세션 쿠키로 바로 "성공"하던 문제. 노벨피아는 서버 세션이 끝나도 `AUTOLOGIN`, `LOGINKEY`, `USERKEY`를 브라우저에 남기고, 페이지는 `const mem_no = 0`(손님)을 선언한다. 쿠키 이름만 보던 로그인 완료 판정(viewer 경로와 Bitwarden 자동 입력 모두)이 이 쿠키를 받아 저장해서, 운영에서 로그인은 `CONNECTED`인데 `validate`는 `Valid: false`였다. 이제 노벨피아는 페이지가 회원 번호를 선언할 때만 로그인 완료로 본다(`Platform::login_member_script`).

## [0.13.0] - 2026-12-01

### 추가
- 씨네스트 Bitwarden 자동 로그인(실제 로그인 화면 재기록 `datasource/records/cineaste.co.kr-20261201_151056`). 서버 설정 `[bitwarden.items]`에 `cineaste` 항목이 있으면 imauth가 Turnstile 봇 검사 체크박스를 두 번까지 누르고, 늦게 나타나는 로그인 폼(`#login_id`, `#login_pw`)에 vault의 아이디와 비밀번호를 넣어 제출한다. "자동로그인" 칸은 그대로 켜지므로 31일짜리 `ck_auto` 세션을 받는다. 그림 퍼즐, reCAPTCHA, 남은 봇 검사, 틀린 비밀번호는 viewer로 넘긴다.
- 노벨피아 Bitwarden 자동 로그인(실제 로그인 기록 `datasource/records/novelpia.com-20261201_161057`). `novelpia` 항목이 있으면 로그인 대화상자(`#login_box`)가 열릴 때까지 기다렸다가 이메일과 비밀번호를 넣어 제출한다.
- 자동 입력이 제출한 로그인의 응답 페이지에서만 `alert()`를 막고, 세션 쿠키가 없으면 거절로 처리한다(`submission.js`). 노벨피아는 성공해도 환영 `alert()`를 띄우므로 쿠키로 판정한다. 그누보드처럼 틀린 비밀번호를 `alert()`로 알리는 사이트에서 viewer 화면이 대화상자에 멈추지 않는다.

### 수정
- provider 기록기의 체크포인트가 페이지 이동 중이거나 탭이 막 닫힐 때 기록 전체를 잃고 종료되던 문제. 이동이 끝나기를 기다렸다가 다시 시도하고, 닫힌 탭이면 열린 다른 탭으로 넘어간다. 그래도 실패한 체크포인트는 오류만 출력하고 기록을 이어 간다.
- provider 기록기가 요청 본문(form, JSON, multipart)의 값을 기본으로 모두 가린다. 이름 목록으로 고르던 방식은 노벨피아가 비밀번호를 보내는 필드 `wd`를 놓쳐 실제 비밀번호가 `readyForGit: true`인 HAR에 남았다. 이제 `url`, `auto_login`, `lang` 같은 이동/선택 필드만 값을 남긴다. 실패한 요청의 HAR 응답에도 `status` 등 필수 필드를 채우고, 실패한 체크포인트를 다시 찍을 때 새 번호를 쓴다.
- provider 기록기가 계정 번호를 가린다. 노벨피아 기록의 쿠키 이름(`is_member_<회원번호>_…`)과 `mem_no` 쿼리에 회원 번호가 남는데도 `readyForGit`이 `true`였다. 쿼리와 JSON의 `mem_no`, `member_id`, `mb_id`, `user_id` 같은 키, 쿠키 이름 안의 다섯 자리 이상 숫자, 페이지 스크립트의 `const mem_no = …` 같은 대입을 가리고, 남은 대입은 검사에서 잡는다.
- CI가 로그인 페이지 스크립트 테스트(`bitwarden-login`, `cineaste-login`, `login-submission`)를 돌린다. 전에는 `node --test`가 provider 기록기 테스트만 돌려서 이 테스트들이 CI에서 실행되지 않았다.

## [0.12.0] - 2026-12-01

### 추가
- 씨네스트(`Platform::Cineaste`, proto `PLATFORM_CINEASTE = 6`) 로그인. 로그인 페이지(`cineaste.co.kr/bbs/login.php`)가 열리면 "자동로그인"(`#login_auto_login`)을 켠다. 그누보드의 클릭 처리기는 `confirm()` 대화상자를 띄우므로 칸을 직접 켠다. 세션 쿠키는 그누보드가 `md5("ck_auto")` 이름으로 저장하는 자동로그인 키 `a3e94372a6379bc1ae3698dfdf38595b`다. 실제 로그인 화면은 `datasource/records/cineaste.co.kr-20261201_105537`에 기록했다.
- 씨네스트 세션 확인은 브라우저로 한다(`ProbeVia::Browser`, `SessionCheck::PageMarkers`). 일반 HTTP 요청은 Cloudflare Turnstile 봇 검사(HTTP 403)에 막히므로 imauth 브라우저로 홈 페이지를 열어 로그아웃 링크가 있는지 본다.
- `BrowserService`의 `FetchPage`, `FetchAttachment`: 로그인된 imauth Chromium 안에서 페이지 HTML을 받고 첨부 파일 바이트와 이름을 받는다. 플랫폼별 허용 도메인(씨네스트, 네이버 블로그와 그 첨부 도메인) 밖으로 주 프레임이 가면 막는다. 파일은 CDP `Fetch` 응답 가로채기와 `IO.read`로 20 MiB까지 읽는다. 한 번에 하나, 요청 사이 3초(첨부 뒤 15초) 간격, 대기 4개. 봇 검사(Turnstile, reCAPTCHA v2) 체크박스는 두 번까지 눌러 보고, 그림 퍼즐이나 실패는 `CHALLENGE_REQUIRED`와 뷰어 URL로 사용자에게 넘긴다. 참조 페이지가 파일로 답하면 90초를 기다리지 않고 바로 실패하고, 이전 요청이 남긴 파일이 첨부 결과로 나가지도 않는다. Rust CLI와 Python CLI의 `fetch-page`, `fetch-attachment`, Python `fetch_page`/`fetch_attachment`, TypeScript `fetchPage`/`fetchAttachment`를 추가했다.

### 수정
- provider 기록기가 요청 본문(form, JSON, multipart)을 필드별로 가린다. 전에는 `cf-turnstile-response` 같은 봇 검사 응답 토큰과 `mb_id` 같은 로그인 아이디가 HAR에 그대로 남는데도 `readyForGit`이 `true`였다. 남은 봇 검사 응답 토큰은 이제 `readyForGit`을 막는다. 다운로드 `nonce`(URL 인코딩된 것 포함)와 그누보드 회원 표시(`showSideView` 인자, 회원 이미지 경로, 회원 아이디 검색)도 가리고, 검사기는 URL 인코딩된 가림 표식(`%5BREDACTED%5D`)을 남은 비밀값으로 보지 않는다.

## [0.11.0] - 2026-12-01

### 변경
- 뷰어 입력이 제자리에서 이루어진다. 하단 입력 막대를 없앴다. 편집 중인 원격 입력 칸 위에 보이지 않는 실제 입력 칸을 겹쳐 두고, 글자와 캐럿, IME 조합은 원격 페이지가 그린다. 그래서 한글 ㅎ → 하 → 한이 입력하는 대로 로그인 칸 안에 나타난다(`Input.imeSetComposition`, 새 `ime` 뷰어 메시지, 확정은 `Input.insertText`). ⌫ ⇥ ↵ 줄은 입력하는 동안에만 휴대폰 키보드 위에 보인다. 실제 Chromium에서 휴대폰 에뮬레이션 뷰어(한글 조합, 취소, Backspace, 비밀번호 칸)와 데스크톱 마우스 뷰어로 처음부터 끝까지 확인했다.

### 수정
- 키보드를 내려 입력 칸이 포커스를 잃으면 조합 중이던 글자를 확정한다. 전에는 원격 칸에 미확정 조합이 남았다.
- `imauth validate`가 `Verified by provider`를 출력한다. 이제 CLI에서 provider가 직접 답했는지, 아니면 저장된 쿠키만 보고 낸 결과인지 알 수 있다.

## [0.10.0] - 2026-12-01

### 추가
- 로그인할 때 로그인 상태를 유지한다. 로그인 페이지가 열리면 imauth가 Naver의 "로그인 상태 유지"(`#loginStay`, 기본값 꺼짐)를 켜고, Munpia의 "자동 로그인"(`#isAutoLogin`)은 켠 상태로 둔다. 이 설정이 없으면 Naver의 `NID_AUT`/`NID_SES`가 브라우저 세션 쿠키였다. 운영 서버에 저장된 Naver 세션은 이미 Naver가 거부한 상태였는데도 `ValidateSession`은 여전히 유효하다고 보고했다.
- provider 세션 확인: `ValidateSession`과 `GetConnectionStatus`가 저장된 쿠키로 일반 HTTP 요청을 한 번 보내 provider의 응답을 읽는다(Instagram/Threads `/accounts/edit/`, Naver `user2/help/myInfo`, Munpia 로그인 페이지 리디렉션, Novelpia `const mem_no`). 세션이 바뀌지 않았으면 판정 결과를 5분 동안 캐시한다. provider에 연결할 수 없으면 저장된 쿠키 기준 결과로 돌아간다. `ValidationResult`에 `verified`가 추가됐다(Python `SessionValidation.verified`, TypeScript `SessionValidation.verified`).
- 세션 갱신: 서버가 `IMAUTH_SESSION_REFRESH_INTERVAL_SECS`마다(기본값 21600, `0`이면 끔) 저장된 세션을 하나씩 확인하고 provider가 설정한 쿠키를 저장한다. 그래서 재발급된 토큰과 늘어난 만료 시각이 유지된다. `Set-Cookie` 수명은 Chromium처럼 400일로 제한한다.

## [0.9.2] - 2026-11-30

### 수정
- iPhone에서 원격 텍스트 칸을 누르면 이제 키보드가 올라온다. iOS Chrome은 캔버스 탭에서 호출한 `focus()`를 무시해서, 입력 막대를 한 번 더 눌러야 키보드가 나타났고 화면도 위로 튀었다. 이제 뷰어가 페이지의 텍스트 칸 위에 투명한 실제 입력 칸을 겹쳐 둔다(서버가 0.7초마다 위치를 보내며, 보이고 맨 위에 있는 칸만 대상). 그래서 탭이 실제 입력 칸에 닿고, 그 뒤 포커스가 입력 막대로 옮겨 간다.
- 탭 메뉴에서 다른 탭을 고르면 화면이 이전 탭에서 멈춰 있었다. Chromium은 백그라운드 탭을 그리지 않기 때문이다. 이제 뷰어가 보여 주는 탭을 앞으로 가져온다.
- 탭 메뉴가 보일 때 상단 막대가 넘치지 않는다(상태 문구를 숨기고, 휴대폰에서는 버튼 폭을 줄인다). 그래서 −, 배율 표시, +가 화면 안에 남는다.

## [0.9.1] - 2026-11-30

### 변경
- 뷰어 배율의 기본값이 자동 맞춤이 됐다. 화면보다 넓은 페이지(375 px 휴대폰에서 Munpia 480 px, Instagram 463 px)는 콘텐츠 폭으로 배치한 뒤 화면에 맞게 줄인다. 그래서 더는 잘리지 않고, 입력 칸에 포커스가 갈 때 옆으로 밀리지도 않는다. −/+로는 여전히 고정 배율을 정하고, 배율 표시를 누르면 자동으로 돌아간다.
- Novelpia 로그인은 페이지가 열리자마자 로그인 대화상자를 띄운다. `novelpia.com/login/`은 홈 페이지를 그리고 이메일 입력 폼은 `#member_login_modal` 대화상자에 있으므로, imauth가 페이지의 `member_login_modal_on()`을 한 번 호출한다(실패해도 로그인은 계속되고 경고 로그만 남긴다). `PageDriver`에 `run_script`가 추가됐다.

## [0.9.0] - 2026-11-30

### 변경
- 버전 0.9.0. README 설치 링크와 TypeScript 패키지 저장소 주소가 이제 `github.com/lowapple/imauth`를 가리키고(예전 `imyounjs/imauth` 링크는 404를 돌려줬다), TypeScript lockfile 버전이 패키지 버전과 맞는다.
- **호환성 깨짐 (chrome image):** Kasm 데스크톱을 CDP screencast 뷰어로 바꿨다. chrome 이미지는 이제 `debian:bookworm-slim`에 Chromium을 데스크톱 없는 Xvfb 디스플레이에 띄운다(1.13 GB 대신 약 430 MB, xfce와 KasmVNC 없음). 뷰어 URL은 그대로지만 페이지가 기기에 맞춰진다. 휴대폰은 터치 입력이 되는 모바일 에뮬레이션 화면을, 데스크톱은 데스크톱 크기 페이지를 받는다. 글자는 실제 입력 칸을 거쳐 들어가므로 한글 IME, 붙여넣기, 일회용 코드 자동 완성이 동작한다.
- **호환성 깨짐 (deploy):** Chromium 프로필 경로가 `/home/kasm-user/.config/chromium`에서 `/home/imauth/.config/chromium`으로 옮겨졌다(UID는 1000 그대로). chrome 볼륨 대상을 바꿔야 한다. `VNC_RESOLUTION`, `VNC_PW`와 나머지 Kasm 변수는 없어졌고, `BROWSER_WINDOW_SIZE`로 유휴 창 크기를 정한다. Chromium이 139에서 현재 Debian 빌드로 바뀌므로, Kasm 이미지로 되돌릴 가능성이 있다면 업그레이드 전에 프로필을 백업한다.
- 뷰어 프록시가 더는 Kasm 전용 `?enable_webp=0` 리디렉션을 붙이지 않고, CSP에서 `'unsafe-eval'`, `'unsafe-inline'` 스타일, blob worker를 뺐다.
- `docker-compose.dev.yml`은 Kasm 시작 스크립트와 CDP relay 사본을 내장하는 대신 chrome 이미지를 빌드한다.
- 뷰어가 WebSocket origin 전체(scheme, host, port)를 `VIEWER_ALLOWED_ORIGINS`와 대조한다. 프록시는 `Host`를 포트까지 포함해 전달하고 클라이언트가 보낸 `X-Forwarded-Host`는 버리며, CSP에서 `connect-src`를 `'self'`로 제한한다.
- 뷰어는 길이 제한이 있는 큐로 입력을 순서대로 적용하고, 더는 화면에 없는 페이지를 겨냥한 입력은 버린다. 프레임은 명시적인 수신 확인을 받으며 한 번에 하나씩 스트리밍하고, `about:blank`로 시작하는 팝업도 따라가며, 브라우저는 뷰어 하나만 조작할 수 있다. 터치 이벤트는 사양에 맞는 한 손가락 이벤트로 보내고, 긴 삭제와 붙여넣기는 나눠 보내며, 복사/붙여넣기는 로컬에서 처리한다. 뷰어가 시작에 실패하거나 멈추면 `/healthz`가 503을 돌려주고 컨테이너가 재시작된다.
- 컨테이너 이미지는 이제 `ghcr.io/lowapple`에 게시한다(`docker.lowapple.io` 대체). pull 위치와 이미지 참조를 그에 맞게 바꿔야 한다.


## [0.8.1] - 2026-10-01

### 수정
- Chromium 139가 HTTP/1.0 CDP 준비 요청을 거부해 브라우저 로그인이 시작되지 않던 문제를 수정했다.
- 다른 사이트의 PWA에서 연 로그인 뷰어가 인증 쿠키를 유지하지 못해 403을 표시하던 문제를 수정했다.

## [0.8.0] - 2026-09-08

### 추가
- Chrome을 필요할 때 시작한다. sidecar는 작은 CDP supervisor만 띄운다. 첫 로그인 때 Chromium, KasmVNC, 데스크톱을 시작하고, 마지막 연결이 끝난 뒤 유휴 시간이 지나면 데스크톱을 멈춘다(`IMAUTH_BROWSER_IDLE_TIMEOUT_SECS`, 기본값 60초). 유휴 메모리가 데스크톱 전체 수준에서 거의 0으로 줄어든다. 새 조정값: `IMAUTH_BROWSER_ACQUIRE_TIMEOUT_SECS`, `IMAUTH_CDP_CONNECT_TIMEOUT_SECS`, `IMAUTH_PAGE_TIMEOUT_SECS`, `IMAUTH_LOGIN_TIMEOUT_SECS`, `IMAUTH_MAX_PENDING_LOGINS`.
- 로그인 수명 주기의 모든 단계에 시간 제한을 둔다. 슬롯 대기, 페이지 작업, 사용자 입력, 정리 작업마다 기한이 있고, 동시 로그인이 한도를 넘으면 끝없이 줄 세우는 대신 gRPC `RESOURCE_EXHAUSTED`로 거절한다.
- 로그인 쿠키와 최종 세션 상태를 이제 하나의 SQLite 트랜잭션으로 커밋한다. 저장 오류가 나거나 세션이 삭제됐으면 로그인 전체를 롤백하고, 커밋에 성공했을 때만 `Connected`를 보고한다.
- CDP 연결이 끊기면 잡고 있던 슬롯과 같은 탭에 다시 붙는다. 입력 중이던 폼 내용과 뷰어 URL이 그대로 남는다.

### 수정
- 브라우저 재연결에 실패해도 이전 로그인 탭이 공유 브라우저 안에 남지 않는다. 정리 작업은 자기 소유 target을 닫는 용도로만 일회용 연결을 열고, 호출자의 timeout이 이미 지났어도 닫기를 끝까지 마친다.
- supervisor는 죽었지만 Chromium은 살아 있는 경우(OOM kill 상황), Chrome 런타임이 프로필의 `Singleton*` 잠금을 지우고 두 번째 데스크톱을 띄우는 대신 살아 있는 브라우저를 넘겨받는다.
- 로그인 쿠키 저장이 더는 사용자 로그인 기한과 경쟁하지 않는다. 커밋에는 timeout 뒤 정합성 확인을 포함한 별도의 제한 시간이 주어지므로, 실패로 표시된 세션 아래에 쿠키가 저장되는 일이 없다.
- 브라우저 종료 시 `kasm-user` 소유 프로세스 전체가 아니라 데스크톱 프로세스 트리에만 신호를 보낸다.
- relay 요청들이 브라우저 시작 하나를 함께 기다리고, 장애 중에는 빨리 실패한다. 대기 중인 요청마다 데스크톱을 차례로 다시 시작하던 동작을 없앴다.
- 브라우저 슬롯에 연결할 때 준비되기 전에 닫힌 무관한 탭을 더는 기다리지 않는다.
- CLI 도움말이 더는 API 키 환경 변수 값을 출력하지 않는다.
- CI: chrome 런타임 supervisor 테스트가 이제 모든 push와 PR에서 실행된다. 릴리스 워크플로는 Python SDK 검사를 위해 pytest/anyio를 설치하고, basedpyright 기준선을 유지하며, 생성된 proto stub에서 `result_large_err`를 허용한다.

### 변경
- CLI 채널 명령을 서로 배타적인 명령 분기로 옮겼고, 잘못된 플랫폼 오류는 서버에서 한곳에 모아 처리한다.
- TypeScript SDK의 gRPC 직렬화 어댑터를 단순화했고, Python SDK의 선택적 RPC 오류 처리 중복을 없앴다(동기, 비동기 클라이언트 모두).
- Chrome 메모리 진단과 필요 시 시작 설계를 `docs/`에 문서화했다.
- 에이전트 지침과 ponytail 스킬은 이제 imrule로 관리한다.

### 제거
- 쓰지 않는 직접 Rust 의존성.
- 릴리스 워크플로의 Docker Hub 게시 단계(이미지는 `docker.lowapple.io`에 게시한다).

## [0.7.1] - 2026-08-27

### 수정
- Novelpia 브라우저 로그인이 이제 `USERKEY`, `LOGINKEY`, `ISLOGIN=1`로 이루어진
  일반 인증 세션을 인식한다. `AUTOLOGIN`은 계속 받아들이고, 익명 초기 쿠키는
  계속 거부한다.

## [0.7.0] - 2026-08-25

### 추가
- `PLATFORM_NOVELPIA` (4): Novelpia 브라우저 로그인. 세션 쿠키는 `LOGINKEY`다. Apple 로그인 세션은 `ISLOGIN`을 발급하지 않는다.
- `PLATFORM_MUNPIA` (5): Munpia 브라우저 로그인. 세션 쿠키는 `TOKEN`이다. 태그 4는 Novelpia 몫으로 남겨 둔다.
- 선택형 gRPC TLS: 서버가 TLS를 직접 제공할 수 있고, 두 SDK 모두 보안 채널을 연다(사용자 지정 CA, 서버 이름 재정의).
- 쿠키를 SQLite 저장소 안에 암호화해 저장한다(AES-256-GCM).
- `imauth provider record`: provider 로그인 흐름을 기록하고, 새 플랫폼 온보딩용으로 민감 정보를 지운 검토 가능한 산출물을 만드는 로컬 브라우저 레코더.
- 로그인 세션을 조회하고 관리하는 CLI 명령.

### 변경
- 컨테이너 이미지는 이제 `docker.lowapple.io`에 게시한다(Docker Hub `imyounjs` 네임스페이스 대체). pull 위치와 이미지 참조를 그에 맞게 바꿔야 한다.
- 뷰어 보안을 강화했다. 원격 접근에는 인가가 필요하고, 포트는 기본적으로 loopback에만 열리며, 설정이 잘못되면 compose가 시작을 거부하고, 뷰어 URL은 세션 사이에 재사용하지 않는다.
- 로그인 흐름에서 쓰이지 않던 인증 인프라와 스크린샷 이벤트 필드를 없앴다.

### 수정
- 세션이 취소되면 timeout까지 폴링하지 않고 로그인을 바로 멈춘다.
- 브라우저 슬롯 확보와 쿠키 폴링에 시간 제한을 둔다. 멈춘 로그인은 이제 오류로 실패한다.
- 쿠키 만료 시각과 내보내기 도메인을 검증하고, 저장소는 잘못된 세션 상태 전이를 거부한다.
- `GetStatus`가 쿠키 저장소 오류를 감추지 않고 그대로 드러낸다.
- 쿠키 갱신 API 응답을 플랫폼마다 같은 형태로 맞췄다.
- 뷰어 스트림이 다시 안정적으로 그려진다(WebP 프레임 디코딩 끔).
- Docker: 트래픽을 보내기 전에 Chrome relay listener를 확인하고, 서버 이미지에 레코더 스크립트를 포함한다.
- Python/TypeScript SDK 패키징: 생성된 protobuf 모듈이 제대로 포함되고, wire 타입이 proto 정의와 맞으며, RPC 오류가 타입이 있는 클라이언트 예외로 매핑된다.

## [0.6.0] - 2026-06-29

### 추가
- 로그인 뷰어용 KasmVNC Chromium 브라우저 컨테이너 이미지(`imyounjs/imauth-chrome`). 멀티플랫폼 배포도 빨라졌다.

### 변경
- 컨테이너 이미지는 이제 Docker Hub의 `imyounjs` 네임스페이스(`imyounjs/imauth`, `imyounjs/imauth-chrome`)에 게시한다. 릴리스 파이프라인에서 GHCR 게시를 뺐다.
- `docker-compose.yml`/`docker-compose.dev.yml`: 데이터 루트를 매개변수로 바꿨고(`IMAUTH_DATA_ROOT`), 뷰어 포트 변수 이름을 `IMAUTH_NOVNC_PORT_*`로 바꿨다. noVNC 인증은 계속 꺼져 있으므로 `IMAUTH_VNC_PASSWORD`를 비워 두고 바로 로그인할 수 있다.
- **호환성 깨짐 (config):** 환경 변수 이름을 바꿨다. `IMAUTH_SERVER_ADDRESS` → `IMAUTH_URL`, `IMAUTH_SERVER_HOSTNAME` → `IMAUTH_HOSTNAME`, `IMAUTH_GRPC_HOST_PORT` → `IMAUTH_HOSTPORT`. `.env`를 그에 맞게 고쳐야 한다.
- 기본 Chrome 인스턴스 수를 3개에서 1개로 줄였다(공유 브라우저 하나). 컨테이너/compose 프로젝트 이름을 `service-imauth`로 바꿨다.

### 제거
- **호환성 깨짐 (config):** `IMAUTH_METRICS_PORT`를 없애고 메트릭 서버를 껐다.
- **호환성 깨짐 (config):** `IMAUTH_VNC_PASSWORD`를 없앴다. VNC 비밀번호는 이제 이미지에 고정돼 있다(noVNC 인증은 계속 꺼져 있다).

### 수정
- 로그인: 쿠키 폴링 오류(`ResetWithoutClosingHandshake`)가 반복되면 CDP WebSocket을 다시 연결한다. 끊긴 연결 때문에 사용자 로그인은 성공했는데도 timeout까지 묶여 있던 문제가 없어졌다. 로그인 URL로 새로 연 페이지에서도 저장된 세션 쿠키가 보이고, 재연결할 때 사용자의 로그인 탭은 절대 닫지 않는다.

## [0.5.0] - 2026-06-05

### 제거
- **호환성 깨짐:** PostgreSQL 저장소 백엔드와 관련 어댑터 전부(`PostgresCookieRepository`, `PostgresCredentialRepository`, `PostgresSessionRepository`, `PostgresRefreshTokenRepository`). 이제 프로젝트는 SQLite만 쓴다. 환경에서 `IMAUTH_DATABASE_URL`을 지워야 하며, 데이터는 `data_dir/imauth.db`에 저장된다.

### 변경
- `sqlx` 워크스페이스 의존성에서 `postgres` feature를 더는 켜지 않는다.
- `docker-compose.yml`에 더는 `postgres` 서비스가 없다.
- CI 워크플로가 더는 PostgreSQL 서비스 컨테이너를 띄우지 않는다.

## [0.4.1] - 2026-06-05

### 추가
- Python SDK CLI: `imauth` 패키지에 `imauth` 콘솔 스크립트(`imauth login|status|cancel|cookies|validate|connections|export-netscape|creds-*`)가 포함된다. `uvx --from <wheel-url> imauth ...`로 바로 실행할 수 있다. 연결 기본값은 `IMAUTH_URL` / `IMAUTH_API_KEY`에서 읽는다.

### 변경
- 릴리스 파이프라인이 Docker 이미지를 GHCR(`imauth`, `imauth-chrome`)에 게시하고, Python wheel을 GitHub Release에 첨부한다.

## [0.4.0] - 2026-06-05

### 추가
- 사용자 주도 로그인 방식: 서버가 noVNC로 브라우저를 열고 `viewer_url`을 돌려주면 운영자가 직접 로그인한다. 예전의 자동 계정 정보 입력(credential stuffing) 방식을 사람이 개입하는 더 안정적인 흐름으로 바꿨다.
- Naver 플랫폼 지원: 전체 로그인 URL, 쿠키 도메인(`.naver.com`, `.nid.naver.com`), 세션 쿠키(`NID_AUT`), 도메인 범위 쿠키 필터링.
- PostgreSQL 저장소 백엔드: `PostgresCookieRepository`, `PostgresCredentialRepository`, `PostgresSessionRepository`, `PostgresRefreshTokenRepository`. 매개변수화 쿼리, ON CONFLICT upsert, 자동 스키마 마이그레이션을 지원한다. `IMAUTH_DATABASE_URL`로 설정하고, 값이 없으면 SQLite를 쓴다.
- 환경 변수만으로 설정: `Config::from_env()`가 모든 설정을 `IMAUTH_*` 환경 변수에서 읽는다. TOML 설정 의존성을 없앴으므로 운영자는 `.env`나 환경 변수로만 설정한다.
- Prometheus 메트릭 엔드포인트: 설정 가능한 포트(기본값 9090)의 `/metrics`. gRPC 호출 결과와 브라우저 풀 대기 시간을 기록한다.
- gRPC health check: `tonic-health` reporter를 붙여 Kubernetes probe가 인증 없이 동작한다.
- `PooledBrowserFactory`: 슬롯마다 semaphore를 두고, Chromium 131+의 CDP Host 헤더 거부에 대응해 DNS를 해석하며, 슬롯마다 noVNC 뷰어 URL을 둔다.
- `patches/`에 Chromiumoxide vendored 패치를 두고 protocol과 SDK를 갱신했다. `.cargo/config.toml` patch 교체로 연결한다.
- Docker Compose CDP 연결: Chromium 131+에서 컨테이너 간 CDP 접근을 위해 Xvfb + x11vnc + noVNC + socat을 쓰는 `Dockerfile.chrome`.
- 사용 가능한 모든 `IMAUTH_*` 변수를 설명한 `.env.template`.

### 변경
- **호환성 깨짐 (proto):** `LoginRequest`가 더는 `username`/`password` 필드를 받지 않는다. 서비스 정의에서 `Submit2Fa`와 `SubmitCaptcha` RPC를 없앴다. `SessionState`를 `NeedsCreds`/`Needs2Fa`/`NeedsCaptcha`에서 `WaitingForUser` 상태 하나로 단순화했다. `AuthEvent`에 이제 `viewer_url`과 `session_id` 필드가 있다.
- **호환성 깨짐 (CLI):** `login` 명령이 더는 `--username`/`--password`/`--2fa` 플래그를 받지 않는다. 대신 noVNC 뷰어 URL을 출력하고, 사용자가 브라우저에서 로그인을 마칠 때까지 상태를 스트리밍한다.
- `PageDriver` trait을 단순화했다. 자동화 메서드인 `find_element`, `fill_input`, `click_element`, `click_element_text`, `press_enter`, `get_page_text`를 없애고, 사용자 주도 흐름용 `close`를 추가했다.
- gRPC 메서드가 이제 오류 매핑 전에 메트릭을 기록하므로 성공과 실패 경로가 모두 집계된다.
- SDK를 proto v0.3.0.0에 맞춰 갱신했다. Python과 TypeScript 클라이언트가 새 `viewer_url` 필드와 제거된 RPC를 반영한다.
- 설정의 기본 gRPC 포트를 50051에서 6100으로 바꿨다.
- `config/imauth.example.toml`을 지웠다(`.env.template`으로 대체).

### 수정
- Chromium 131+의 Docker Compose CDP 연결: Chrome이 CDP를 127.0.0.1에만 바인딩하므로, socat 프록시가 외부 9222를 내부 9223으로 전달한다.
- Python/TS SDK에 남아 있던 오래된 클라이언트 참조를 proto v0.3.0.0 필드 이름에 맞췄다.

## [0.3.0.0] - 2026-05-16

### 추가
- Python SDK API 키 지원: `ImauthClient` / `AsyncImauthClient`에 `api_key=...`를 넘기면 모든 호출에 `authorization: Bearer <key>`가 붙는다. TypeScript는 `new ImauthClient(addr, { apiKey })`에 같은 매개변수가 있다. 이것이 없으면 SDK 클라이언트가 인증을 요구하는 서버에 접근할 수 없었다.
- 그동안 빠져 있던 RPC의 Python과 TypeScript SDK 래퍼: `submit_captcha`, `get_status`, `cancel`, `update_cookies`, `validate_session`, `delete_credentials`. 이제 SDK로 서버가 제공하는 모든 엔드포인트를 호출할 수 있다.
- Python SDK와 TS SDK의 `AuthEvent.session_id` 필드. proto의 `session_id`에서 값을 채운다. 이제 호출자가 세션 토큰을 잃지 않고 `Login` → `Submit2FA` / `Cancel` / `GetStatus`를 이어서 호출할 수 있다.
- `imauth-core`의 `SessionBrowserRegistry`: `session_id`를 `Login`을 실행한 바로 그 browser+page에 묶는다. 그래서 동시에 여러 로그인이 진행돼도 `Submit2FA`가 올바른 탭에 코드를 입력한다. 예전에는 브라우저 풀이 아무 브라우저나 돌려줄 수 있어서 세션 간 계정 정보 유출 위험이 있었다.
- `ports/clock.rs`: `Clock` trait, `SystemClock` 구현, `MockClock` 테스트 도우미. 0.2.0.0에서 NATS/refresh를 없앨 때 함께 사라진 port를 되살렸다.
- `auth_interceptor`와 `normalize_api_key`를 노출하는 `imauth-server::auth` 모듈. 통합 테스트가 바이너리와 똑같은 상수 시간 비교와 공백 처리를 검증한다.
- imauth-server 바이너리에서 `dotenvy::dotenv()`를 불러온다(CLI와 같음). 운영자는 두 바이너리에서 똑같은 `.env` 동작을 얻으며, 말없이 동작이 갈리는 일이 없다.
- 테스트: `client.py`/`async_client.py`/`client.ts`용 SDK mock 테스트 14개, `grpc.rs`의 gRPC 변환 테스트 13개, 설정 테스트 10개, 서버 auth-interceptor 테스트 8개, 스냅샷 민감 정보 제거 테스트 4개, register/take/discard/replace를 다루는 ActiveSessionRegistry 테스트, 그리고 `proto_cookie_from`, 브라우저 바인딩 고아 처리, 로그인 전송 실패 로깅, 세션 생성 실패 이벤트 형태에 대한 회귀 테스트.

### 변경
- **호환성 깨짐 (TypeScript SDK):** `submit2FA`, `getStatus`, `cancel`, 계정 정보 호출이 이제 `proto-loader` `keepCase: true`에 맞춰 proto 필드를 snake_case(`session_id`, `twofa_method`)로 보낸다. 예전 camelCase 키는 wire에서 말없이 버려졌으므로, 0.1.0에서 올리는 호출자는 다시 생성하거나 서버를 상대로 다시 테스트해야 한다. 이 수정 전에는 Submit2FA가 100% 동작하지 않았다.
- **호환성 깨짐 (Python SDK):** `AuthEvent`에 `session_id` 필드가 추가됐고, 도우미 함수는 `imauth._converters`로 옮겼다. mock 기반 테스트와의 하위 호환을 위해 `client.py` / `async_client.py`의 밑줄로 시작하는 별칭은 남겨 둔다.
- gRPC `Login` 서버가 이제 `Server::serve_with_shutdown`으로 실행된다. SIGTERM/Ctrl-C를 받으면 브라우저 풀 permit을 새게 두지 않고 진행 중인 스트림을 마저 처리한다.
- 로그인 use case가 모든 단계(브라우저 확보, 페이지 열기, driver.login) 사이에 `tx.is_closed()` 확인을 넣고, 클라이언트 연결이 끊겨 이벤트가 버려지면 로그를 남긴다. 예전 코드는 실패를 말없이 삼키고 Chromium 조작을 계속했다.
- DB 쓰기에 실패하면 `Session::new`가 이제 (저장된 적 없는 새 UUID 대신) 빈 `session_id`로 Final 이벤트를 보낸다. 호출자는 "생성된 적 없음"과 "생성됐다가 실패함"을 구분할 수 있다.
- SQLite DB 디렉터리와 `.db`/`-wal`/`-shm` 파일을 이제 `0o700` / `0o600` 모드로 만든다. `/data`를 bind mount할 때 호스트의 다른 UID로부터 암호화된 계정 정보와 쿠키를 지킨다.
- `selenium/standalone-chromium` Docker 이미지를 `131.0`으로 고정했다. 상위 `:latest`가 바뀌어도 Chromium, CDP, 로그인 선택자가 흔들리지 않는다.
- `imauth-cli`에서 흔적만 남은 `imauth-core` 의존성을 없앴다(CLI는 순수 tonic 클라이언트이고, 이 의존성은 헥사고날 이전 구조에서 물려받은 것이었다).
- `ChromiumOxideBrowserSession::inner`가 이제 `expect()`로 panic하지 않고 `Result<&Browser>`를 돌려준다. 풀 상태 버그가 일반 `ImauthError` 경로로 드러나므로, 앞으로 어떤 코드 경로도 spawn된 task 안에서 실수로 panic해 permit을 고아로 만들 수 없다.
- `SqliteSessionRepository`와 `SqliteRefreshTokenRepository`에 남아 있던 쓸모없는 `#[allow(unused_imports)]`를 정리했다.

### 수정
- Python SDK `client.py`/`async_client.py`가 `Submit2FaRequest`(소문자 `a`)를 참조했지만 proto가 내보내는 이름은 `Submit2FARequest`다. 그래서 실제 서버에 대한 `submit_2fa()` 호출이 모두 `AttributeError`로 실패했다. 두 클라이언트 모두 올바른 이름을 쓰도록 고쳤다.
- Python SDK `get_status()`가 enum 조회와 `IDLE` 대체값 중 하나를 고를 때 `isinstance(resp.status, str)`를 썼다. proto는 `int`를 돌려주므로 조건이 항상 거짓이었고, `get_status`는 실제 세션 상태와 상관없이 늘 `IDLE`을 돌려줬다. 동기, 비동기 클라이언트 모두 공통 `_STATUS_MAP` int→`AuthStatus` 변환으로 바꿨다.
- `UpdateCookiesRequest` proto가 `reserved` 절 없이 필드 태그 1을 건너뛰고 있었다. 나중에 스키마가 바뀌면 이전 클라이언트와 말없이 잘못 파싱될 수 있었다. `reserved 1;`을 추가했다.
- Python SDK `get_credentials`는 이미 `NOT_FOUND`를 `None`으로 매핑했다. 새 `delete_credentials`와 `cancel`도 같은 멱등 방식을 따른다.

### 보안
- Submit2FA에서 세션 간 2FA 탭 오염 위험을 막았다(위의 SessionBrowserRegistry 참고).
- SQLite 데이터베이스 파일 권한을 0600으로 좁혔다.
- Docker 기본 이미지를 고정해, 배포 도중 Chromium이 말없이 업그레이드돼 로그인 선택자가 바뀌는 일을 막았다.

## [0.2.0.0] - 2026-05-15

### 추가
- 서버와 CLI 모두에서 `--api-key` 플래그나 `IMAUTH_API_KEY` 환경 변수로 gRPC 서비스 API 키 인증을 켠다. 요청은 `Authorization: Bearer <key>` 또는 `x-api-key` 메타데이터로 인증한다
- API 키가 없거나 틀리면 거부하고, 올바르면 받아들이며, 비어 있거나 공백뿐인 키는 거부하는지 확인하는 테스트
- 기본 배포에서 인증을 요구할 수 있도록 `docker-compose.yml`에 `IMAUTH_API_KEY`를 연결했다

### 변경
- **호환성 깨짐:** 이제 암호화 키가 필수다. `IMAUTH_ENCRYPTION_KEY`(또는 `[security].encryption_key`)가 없으면 서버가 시작하지 않는다. 예전처럼 프로세스 수명 동안만 쓰는 무작위 키로 대체하던 동작은 없앴다
- gRPC 오류가 더는 내부 오류 세부 정보를 클라이언트에 흘리지 않는다. 내부 오류는 서버 쪽 로그에 남기고 클라이언트에는 일반적인 "Internal server error"로 돌려준다
- Chrome CDP CORS를 `*`에서 `http://localhost:50051`로 좁혔다. docker-compose는 더는 공개 CDP 포트(9222)를 노출하지 않는다
- 컨테이너의 `/data` 디렉터리를 `chmod 700`으로 강화했다
- API 키 비교에 상수 시간 비교(`subtle::ConstantTimeEq`)를 써서 타이밍 부채널을 막는다
- 비어 있거나 공백뿐인 `IMAUTH_API_KEY`는 이제 유효한 bearer token으로 받아들이지 않고 설정되지 않은 것으로 본다

### 수정
- Chrome 드라이버에서 일시적인 페이지 컨텍스트 오류를 처리하고, 입력을 더 안정적으로 하도록 CDP 네이티브 타이핑으로 바꿨다
- 세션 생성에 실패하면 로그인 스트림이 빈 스트림으로 조용히 닫히지 않고 최종 `Failed` 이벤트를 보낸다
- `scripts/chrome-entrypoint.sh`의 TERM/INT trap이 따옴표가 이스케이프된 문자열을 `kill`에 넘겨서, 종료 시 프로세스가 Docker SIGKILL로 강제 종료되던 문제

## [0.1.0.0] - 2026-05-12

### 추가
- 공유 protobuf stub을 새 `imauth-proto` crate로 분리해 서버와 CLI가 함께 쓴다
- 쿠키와 계정 정보 CRUD 작업에 대한 서버 통합 테스트
- TypeScript SDK jest 테스트 기반과 첫 클라이언트 테스트
- Docker 컨테이너의 CDP 프록시 설정용 Chrome entrypoint 스크립트

### 변경
- core를 domain, ports, adapters, application 계층이 분명한 헥사고날 아키텍처로 리팩터링했다
- `LoginUseCase`가 `HashMap<Platform, Arc<dyn PlatformDriver>>`로 여러 플랫폼 드라이버를 지원한다
- 로그인과 2FA 흐름에서 쿠키를 세션 상태에 저장하지 않고 바로 돌려준다
- `map_auth_err` 도우미로 gRPC 오류 매핑을 한곳에 모았다
- 안정성을 위해 Docker `alpine-chrome`을 `selenium/standalone-chromium`으로 바꿨다

### 제거
- NATS 큐 인프라(어댑터, 도메인 모델, port, 설정)
- crate별 protobuf 생성(CLI와 서버의 `build.rs`, `generated/mod.rs`)
- `refresh` application use case
- `natsonly.example.toml` 설정 파일
