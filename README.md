# imauth

gRPC API를 제공하는 브라우저 기반 인증 서비스다. 로그인은 사용자가 직접 조작하는 Chromium과 가벼운 스크린캐스트 뷰어로 진행하며, 휴대폰과 데스크톱 어디서든 2FA, CAPTCHA 같은 대화형 확인을 처리할 수 있다.

## 빠른 시작 (Docker Compose)

```bash
# 1. 예시 env 파일을 복사하고 비밀값을 채운다
cp .env.template .env
# .env에서 다음 값을 채운다:
#   - IMAUTH_ENCRYPTION_KEY  (필수, 32바이트 base64)
#   - IMAUTH_VIEWER_TOKEN    (필수, `openssl rand -hex 32`로 생성)
#   - IMAUTH_API_KEY         (필수, `openssl rand -hex 32`로 생성)

# 2. 모든 서비스 시작
docker compose up -d

# 3. 확인
docker compose ps
```

### 기본 공개 포트

| 호스트 포트 | 컨테이너 / 서비스 | 용도                         | 필요 여부            |
| ----------- | ------------------- | ---------------------------- | -------------------- |
| **6100**  | `server:50051`      | gRPC API                     | ✅ 항상              |
| **6101**  | `chrome-0-proxy:8080` | 브라우저 뷰어 (기본은 loopback) | ✅ 사용자 직접 로그인 |

> **참고:** 다른 서비스와 겹치지 않도록 외부 포트는 모두 `610X` 대역을 쓴다.

뷰어 프록시에는 `IMAUTH_VIEWER_TOKEN`이 필요하다. 생성된 뷰어 URL에 담긴
유효한 토큰은 `HttpOnly`, `SameSite=Strict` 세션 쿠키로 바뀌고, 곧바로 토큰을
뺀 같은 경로로 리디렉션된다. 이후의 정적 자원 요청과 WebSocket 연결은 이 쿠키로
인가한다. 프록시 접근 로그는 꺼져 있고, 뷰어 응답은 캐시와 referrer를 막으며
제한적인 CSP, frame, content-type, permissions 헤더를 붙인다.

gRPC API와 뷰어는 둘 다 `127.0.0.1`에만 공개하며, API 키, 뷰어 토큰, 암호화 키
중 하나라도 없으면 Compose가 시작을 거부한다. 공개하는 서비스가 TLS를 종단하지
않으므로 Compose는 loopback이 아닌 주소로 바인드를 바꾸는 설정을 제공하지 않는다.
뷰어에 원격으로 접속하려면 Tailscale이나 HTTPS 리버스 프록시로 loopback
엔드포인트를 공개한 뒤 `IMAUTH_VIEWER_SCHEME=https`와
`IMAUTH_VIEWER_COOKIE_SECURE=Secure`를 설정한다. 처음 받은 뷰어 URL은 첫
리디렉션이 일어나기 전까지 비밀값으로 다룬다.

### 내부 전용 포트 (호스트에 공개하지 않음)

| 포트 | 서비스         | 용도                           |
| ---- | -------------- | ------------------------------ |
| 9223 | `chrome-0`     | 서버가 쓰는 온디맨드 CDP 릴레이 |
| 9222 | `chrome-0` loopback | Chromium CDP, 브라우저가 실행 중일 때만 쓸 수 있다 |
| 6901 | `chrome-0` | 스크린캐스트 뷰어 (페이지 + WebSocket), 프록시를 거쳐야만 접근할 수 있다 |

## 환경 변수

애플리케이션 환경 변수는 `IMAUTH_` 접두사를 쓴다. Chrome 이미지는 이 밖에 `BROWSER_WINDOW_SIZE`(기본값 `1366x768`)와 `VIEWER_ALLOWED_ORIGINS`도 받는다. 앞의 것은 뷰어가 붙어 있지 않을 때 쓰는 브라우저 창 크기이고, 뒤의 것은 공개 뷰어 origin(`scheme://host:port`, 쉼표로 구분)이다. 뷰어는 이 origin에서 온 WebSocket만 받는다. Compose는 이 값을 `IMAUTH_VIEWER_SCHEME`, `IMAUTH_HOSTNAME`, `IMAUTH_NOVNC_PORT_0`으로 만들어 내므로, 사용자가 실제로 여는 URL과 일치해야 한다.

| 변수                           | 기본값      | 설명                                             |
| ------------------------------ | ----------- | ------------------------------------------------ |
| `IMAUTH_ENCRYPTION_KEY`        | —           | **필수.** base64로 인코딩한 32바이트 AES-256 키  |
| `IMAUTH_API_KEY`               | —           | **필수.** 클라이언트 인증에 쓰는 gRPC API 키     |
| `IMAUTH_VIEWER_TOKEN`          | —           | **필수.** 고정된 브라우저 뷰어 접근 토큰         |
| `IMAUTH_HOSTNAME`              | `localhost` | 브라우저 뷰어 URL에 들어가는 호스트 이름         |
| `IMAUTH_HOSTPORT`              | `6100`      | gRPC(50051)에 연결되는 호스트 포트               |
| `IMAUTH_NOVNC_PORT_0`          | `6101`      | 브라우저 뷰어용 호스트 포트 (예전 이름을 그대로 씀) |
| `IMAUTH_VIEWER_SCHEME`         | `http`      | 공개 뷰어 URL 스킴 (TLS 뒤에서는 `https`)        |
| `IMAUTH_VIEWER_COOKIE_SECURE`  | —           | HTTPS 뷰어 엔드포인트 뒤에서는 `Secure`로 설정   |
| `IMAUTH_DATA`                  | `../imauth-data` | chrome/server 데이터를 보관하는 호스트 디렉터리 |
| `IMAUTH_BROWSER_IDLE_TIMEOUT_SECS` | `60` | 마지막 CDP 연결이 해제되고 이 시간이 지나면 Chromium을 멈춘다 |
| `IMAUTH_BROWSER_ACQUIRE_TIMEOUT_SECS` | `30` | 사용 중인 브라우저 슬롯을 기다리는 최대 시간 |
| `IMAUTH_CDP_CONNECT_TIMEOUT_SECS` | `30` | Chrome 인스턴스 하나에 주는 연결 시간 한도 (콜드 스타트 포함) |
| `IMAUTH_PAGE_TIMEOUT_SECS` | `30` | 로그인 페이지 이동 제한 시간 |
| `IMAUTH_LOGIN_TIMEOUT_SECS` | `300` | `WaitingForUser`부터 세는 사용자 로그인 시간 한도. 저장에는 따로 5초 한도가 있다 |
| `IMAUTH_MAX_PENDING_LOGINS` | `8` | 설정된 CDP 엔드포인트 수를 넘어 추가로 받아들이는 로그인 수 |
| `IMAUTH_SESSION_REFRESH_INTERVAL_SECS` | `21600` | 저장된 세션을 provider에 확인하는 주기 (`0`이면 끈다) |

### Bitwarden과 Browser Use

서버 설정에 플랫폼별 Bitwarden 항목 UUID를 등록하면 자동 로그인을 사용할 수 있다.
인식 가능한 TOTP 폼에는 등록 항목의 현재 코드를 입력하고, 수동 인증은 viewer에서 진행한다.
[Bitwarden과 Browser Use 설정](docs/bitwarden-browser-use.md)에서 서버 설정과 Python SDK 사용법을 확인할 수 있다.

### 브라우저 수명 주기와 로그인 한도

Chrome 사이드카는 작은 CDP supervisor와 뷰어 서버만 띄운다. 첫 CDP 요청이
들어오면 비공개 Xvfb 디스플레이(데스크톱이나 VNC 서버는 없다)에서 Chromium을
시작하고, 동시에 들어온 요청은 그 시작 과정을 함께 기다린다. `GET :9223/healthz`는
Chrome을 띄우지 않고 supervisor만 확인한다. 마지막 CDP 연결이 닫히고 유휴 시간이
지나면 Chromium은 멈추지만, 마운트된 프로필은 다음 로그인에 쓸 수 있게 남는다.
뷰어 탭만으로는 브라우저가 시작되지도, 계속 살아 있지도 않으므로 API로 로그인을
먼저 시작한 뒤 그 뷰어 URL을 연다.

### 세션을 로그인 상태로 유지하기

- **로그인 유지 체크박스.** 로그인 페이지가 열리면 imauth는 Naver의
  "로그인 상태 유지"와 씨네스트(Cineaste)의 "자동로그인"을 켜고 Munpia의 "자동 로그인"은 켜진 채로 둔다. 그래서 두
  곳의 세션 쿠키는 브라우저가 닫힌 뒤에도 남는다. 이 설정이 없으면 Naver의
  `NID_AUT`/`NID_SES`는 브라우저 세션 쿠키가 되고, Naver는 머지않아 이 쿠키를
  받지 않는다. Novelpia는 이메일 로그인 때 항상 수명이 긴 `AUTOLOGIN`을
  발급하고, Instagram의 `sessionid`는 따로 고를 것 없이 수명이 길다.
- **Provider 확인.** `ValidateSession`과 `GetConnectionStatus`는 저장된 쿠키만
  보고 판단하지 않고 provider에 직접 묻는다. 브라우저 없이, 저장된 쿠키를 실은
  평범한 HTTP 요청을 한 번 보낸다. Instagram/Threads는 `/accounts/edit/`를,
  Naver는 `nid.naver.com/user2/help/myInfo`를 요청한다(로그아웃 상태면 로그인
  페이지로 리디렉션된다). Munpia는 로그인 페이지를 요청한다(로그인 상태면
  `www.munpia.com`으로 리디렉션되고, 그 밖의 리디렉션은 판정할 수 없는 것으로 본다). Novelpia는 홈 페이지의 `const mem_no`를 읽는다
  (0이면 비회원이다). 씨네스트는 일반 HTTP 요청이 봇 검사(HTTP 403)에 막히므로
  imauth 브라우저로 홈 페이지를 열어, 머리글에 `bbs/logout.php` 링크가 있으면
  로그인, `bbs/login.php`만 있으면 로그아웃으로 본다(아래 브라우저로 받기와 같은
  브라우저 자리와 한도를 쓴다). 바뀌지 않은 세션에 내린 판정은 5분 동안 다시 쓴다.
  provider에 닿지 못하거나 provider가 다른 형태로 응답하면 저장된 세션 쿠키를
  기준으로 판단하고, 이때 `ValidationResult.verified`는
  `false`다.
- **갱신.** 서버는 `IMAUTH_SESSION_REFRESH_INTERVAL_SECS`마다(기본값은 6시간이고,
  서버가 시작한 시점부터 센다) 저장된 모든 세션에 이 확인을 돌린다. 판정이 나는
  응답에서 provider가 설정한 쿠키는 저장하므로, 재발급된 토큰과 더 늦어진 만료
  시각이 저장된 값을 대신한다. provider가 세션 쿠키를 만료시키면 그 세션은
  로그아웃 상태로 표시된다.

### 로그인된 브라우저로 페이지와 첨부 받기

쿠키를 꺼내 다른 HTTP 클라이언트로 보내면 봇 검사에 막히는 사이트를 위해,
`BrowserService`가 imauth Chromium 안에서 직접 페이지를 열고 첨부를 받는다.

- `FetchPage(platform, url)`는 페이지를 열어 최종 URL, HTTP 상태, 제목, HTML을
  돌려준다. `FetchAttachment(platform, url, referer_url)`는 `referer_url`이 있으면
  그 글을 먼저 열고, 그 글을 Referer로 첨부 링크를 열어 파일 이름
  (`Content-Disposition` 또는 URL)과 바이트를 돌려준다. 파일은 Chromium의 CDP
  `Fetch` 응답 가로채기로 읽으므로 브라우저 다운로드 폴더에 남지 않는다. 참조
  페이지 자신이 파일로 답하면(다운로드 링크를 참조 페이지로 넘긴 경우) 기다리지
  않고 바로 실패한다.
- 두 RPC 모두 스트림이다. `LOADING`, 필요하면 `CHALLENGE_REQUIRED`(뷰어 URL 포함),
  마지막에 `COMPLETED`가 온다. 실패는 gRPC 상태로 끝난다: 허용되지 않은 URL은
  `INVALID_ARGUMENT`, 크기 상한과 대기 초과는 `RESOURCE_EXHAUSTED`, 파일 대신
  페이지가 오거나 봇 검사가 풀리지 않으면 `FAILED_PRECONDITION`, 시간 상한은
  `DEADLINE_EXCEEDED`.
- **허용 도메인.** 씨네스트는 `cineaste.co.kr`, `www.cineaste.co.kr`, 네이버는
  `blog.naver.com`, `m.blog.naver.com`, `download.blog.naver.com`만 연다(https,
  기본 포트). 주 프레임이 다른 곳으로 가면(리디렉션 포함) 그 요청을 막고 실패한다.
  다른 플랫폼은 이 RPC를 쓸 수 없다.
- **한도.** 한 번에 하나만 실행하고, 뒤에서 기다리는 요청은 4개까지다. 페이지
  다음에는 3초, 첨부 다음에는 15초를 쉬고 다음 요청을 시작한다. 로그인과 같은
  브라우저 자리를 쓰므로 로그인 중이면 기다린다. 페이지는 8 MiB, 파일은 20 MiB까지,
  사람 없이 진행하는 한 번의 로드는 90초까지다.
- **봇 검사.** Cloudflare Turnstile(씨네스트 전체)과 Google reCAPTCHA v2
  (씨네스트 첨부마다 뜨는 "자동수집방지")의 체크박스를 두 번까지 눌러 본다. 그림
  퍼즐은 누르지 않는다. 그래도 남으면 `CHALLENGE_REQUIRED`로 뷰어 URL을 보내고,
  사용자가 뷰어에서 통과할 때까지 `IMAUTH_LOGIN_TIMEOUT_SECS`만큼 기다린 뒤 같은
  요청을 이어 간다. Turnstile 통과 기록(`g5_bot_ok` 쿠키)은 하루 동안 남고 브라우저를
  다시 띄워도 유지된다.

```bash
imauth fetch-page --platform naver --url https://m.blog.naver.com/<id>/<글번호> --out post.html
imauth fetch-attachment --platform cineaste \
  --url 'https://cineaste.co.kr/bbs/download.php?bo_table=psd_caption&wr_id=<글>&no=0&nonce=<값>' \
  --referer 'https://cineaste.co.kr/bbs/board.php?bo_table=psd_caption&wr_id=<글>' --out-dir .
```

Python SDK는 `client.fetch_page()`, `client.fetch_attachment()`(이벤트 반복자),
TypeScript SDK는 `fetchPage()`, `fetchAttachment()`(스트림)이고, 둘 다 수신 한도를
32 MiB로 올린다. 네이버 첨부 링크(`download.blog.naver.com/open/...`)는 시간이 지나면
403이 되므로 글을 받은 직후에 쓴다.

### 브라우저 뷰어

뷰어 URL을 열면 작은 페이지가 뜬다. 이 페이지는 CDP 스크린캐스트 API로 로그인
탭을 스트리밍하고, 입력을 그 탭으로 다시 보낸다.

- 페이지는 자기 크기와 터치스크린 여부를 알린다. Chromium은 그 화면을
  에뮬레이션하므로 휴대폰에서는 터치 입력을 받는 모바일 로그인 페이지가,
  데스크톱에서는 마우스와 휠 입력을 받는 데스크톱 크기 페이지가 나온다.
  휴대폰에서는 키보드가 열려 있는 동안에도 에뮬레이션 높이가 그대로다.
- 휴대폰에서는 원격 페이지의 텍스트 필드 위에 투명한 실제 입력 요소를 겹쳐
  둔다(위치는 0.7초마다 갱신한다). 그래서 필드를 탭하면 실제로는 입력 요소를
  기본 방식으로 탭한 것이 되고, iOS가 키보드를 띄우는 것도 이 때문이다. 다른
  곳을 탭하면 키보드가 열리지 않는다.
- 입력은 별도 입력 막대 없이 그 자리에서 한다. 보이지 않는 실제 입력 요소 하나가
  편집 중인 원격 필드 위에 놓이므로(탭할 때와 페이지가 포커스된 필드를 알려 올
  때 그 자리로 옮긴다) 기기 키보드, 붙여넣기, 일회용 코드 자동 완성, IME 후보
  창이 그 자리에서 동작한다. 사용자가 보는 글자와 캐럿은 원격 페이지가 그린
  것이다. 아직 확정되지 않은 IME 조합은 `Input.imeSetComposition`으로 원격
  필드가 직접 보여 주고(한글 ㅎ → 하 → 한이 입력하는 대로 나타난다), 확정된
  텍스트는 `Input.insertText`로, 삭제는 Backspace로 보낸다. 조합 이벤트 없이
  편집하는 키보드(iOS 한글 키보드는 ㄱ을 가로 바꿀 수 있다)의 입력은 단순한
  차이(diff)로 전달된다. 포커스된 페이지 필드가 비밀번호 필드면 입력 요소도
  비밀번호 필드로 바뀐다.
- 휴대폰에서 입력하는 동안에는 키보드 위 막대에 ⌫(여기서 아무것도 입력하지
  않았어도 원격 Backspace를 보낸다), ⇥(다음 필드), ↵가 나온다.
- 배율은 기본이 자동이다. 페이지를 불러올 때마다(단일 페이지 앱은 2초마다)
  뷰어가 페이지 너비를 재고, 화면보다 넓은 페이지는 원래 너비로 배치한 뒤
  화면에 맞게 줄인다(최소 50%). 그래서 잘리는 곳이 없고, 필드에 포커스가 가도
  화면이 옆으로 밀리지 않는다. −/+ 버튼을 누르면 50%에서 125% 사이의 고정
  배율로 바뀌고(브라우저별로 기억한다), 배율 표시를 탭하면 자동으로 돌아간다.
- 프레임은 JPEG이고 뷰어가 받을 때마다 확인 응답을 보내므로, 연결이 느리면
  프레임이 밀려 쌓이지 않고 프레임 속도가 낮아진다.
- 새 탭과 팝업은 자동으로 보여 주고, 로그인 페이지가 둘 이상 열리면 탭 메뉴가
  나타난다. Chromium은 백그라운드 탭을 그리지 않으므로, 보여 주는 탭은 앞으로
  가져온다.
- 뷰어를 닫으면 에뮬레이션이 풀린다. user agent는 절대 바꾸지 않는다.
- 브라우저를 조작하는 뷰어는 하나뿐이다. 다른 곳에서 뷰어를 열면 제어권을
  넘겨받고, 이전 뷰어에는 "여기서 계속하려면 누르세요" 안내가 뜬다. 자동 재연결은 제어권을
  가져가지 않는다. 더 이상 화면에 없는 페이지를 향한 입력은 버리고, 입력은
  크기가 제한된 큐를 거쳐 순서대로 적용한다.
- 터치는 한 손가락만 지원한다(배율은 버튼으로 바꾼다). 복사, 잘라내기,
  붙여넣기는 휴대폰이나 PC의 로컬 입력칸 안에서 처리하고, 전체 선택과 실행 취소는 원격
  필드로 보낸다.
- 뷰어 서버가 시작하지 못하거나 멈추면 `/healthz`가 503을 보고하고,
  supervisor가 종료되어 컨테이너가 재시작된다.

로그인 준비 시간은 사용자 입력 시간과 따로 제한한다. 한도는 슬롯 대기 + 설정된
엔드포인트마다 연결 시간 한도 하나 + 페이지 시간 한도 두 개(타깃 생성과 이동)다.
오래 걸리는 작업은 모두 스트림 끊김과 세션 취소를 감시한다(250ms마다 확인한다).
브라우저 정리와 최종 상태 기록에는 각각 5초 한도가 따로 있다. 서버는 한도를
넘는 요청을 gRPC `RESOURCE_EXHAUSTED`로 거부하며, 클라이언트는 다른 로그인이
끝난 뒤 다시 시도하면 된다. 풀 크기는 `IMAUTH_CDP_URLS`를 따른다(엔드포인트마다
활성 로그인 하나). 예전 TOML `max_pool_size` 필드는 Chrome 컨테이너를 만들지도,
그 수를 제한하지도 않는다.

끊긴 CDP 연결은 잡아 둔 슬롯과 같은 탭에 다시 붙으므로, 입력하던 폼 내용과 뷰어
URL이 그대로 유지된다. 브라우저 프로세스나 타깃 자체가 사라졌다면 그 시도는
실패한다. 로그인은 암호화된 쿠키와 최종 세션 상태를 SQLite 트랜잭션 하나로
커밋한다. 저장 오류가 나거나 세션이 삭제되었으면 로그인 기록 전체를 롤백하며,
커밋에 성공했을 때만 `Connected`가 된다.



## 한 호스트에서 여러 인스턴스 실행하기

포트는 겹치지 않도록 묶음 단위로 나눠 배정한다.

| 인스턴스   | gRPC | 뷰어 포트   |
| ---------- | ---- | ----------- |
| 인스턴스 A | 6100 | 6101        |
| 인스턴스 B | 6110 | 6111        |
| 인스턴스 C | 6120 | 6121        |

스택마다 시작하기 전에 `.env`를 그에 맞게 고친다.

## 컨테이너 이미지

게시된 컨테이너 이미지는 `VERSION`에 적힌 버전에서 앞의 `v`를 뺀 값을
버전으로 쓴다.

| 이미지                      | 내용                                   |
| --------------------------- | -------------------------------------- |
| `ghcr.io/lowapple/imauth`              | gRPC 서버 + CLI (slim 런타임)          |
| `ghcr.io/lowapple/imauth-chrome`       | Chromium + 스크린캐스트 뷰어 사이드카  |
| `ghcr.io/lowapple/imauth-chrome-proxy` | 인증을 거치는 브라우저 뷰어 프록시     |

```bash
# 특정 릴리스 받기 (또는 :latest)
docker pull ghcr.io/lowapple/imauth:0.12.0
docker pull ghcr.io/lowapple/imauth-chrome:0.12.0
docker pull ghcr.io/lowapple/imauth-chrome-proxy:0.12.0
```

로컬 이미지 빌드는 Makefile로 한다.

```bash
make docker              # ghcr.io/lowapple/imauth 빌드
make docker-chrome       # ghcr.io/lowapple/imauth-chrome 빌드
make docker-chrome-proxy # ghcr.io/lowapple/imauth-chrome-proxy 빌드
make deploy-all     # buildx 멀티 아키텍처 빌드 + 모든 이미지 푸시
```

## SDK

소스는 `sdk/python/`과 `sdk/typescript/`에 있다.

### Python — GitHub Release에서 설치

wheel은 proto stub을 다시 생성해 빌드한 뒤 GitHub Release마다 첨부한다. 따라서
저장소를 clone하거나 `protoc`를 실행하지 않고 바로 설치할 수 있다.

```bash
# 태그와 버전은 Releases 페이지에 있는 것으로 바꾼다
pip install https://github.com/lowapple/imauth/releases/download/v0.12.0/imauth-0.12.0-py3-none-any.whl
```

```python
from imauth import ImauthClient
from imauth.models import Platform

client = ImauthClient("localhost:6100", api_key="<IMAUTH_API_KEY>")
for event in client.login(Platform.INSTAGRAM):
    print(event.status, event.viewer_url)  # open viewer_url to finish login
```

> 소스에서 설치하는 방식(`pip install "git+https://github.com/lowapple/imauth.git#subdirectory=sdk/python"`)은
> **지원하지 않는다**. 생성되는 `imauth/v1/*_pb2.py` stub은 gitignore 대상이라
> 릴리스 빌드 중에만 만들어진다. 배포된 wheel을 대신 쓴다.

#### `uvx`로 CLI 실행

wheel에는 `imauth` 콘솔 스크립트가 들어 있어서, 아무것도 영구 설치하지 않고
셸에서 바로 서버를 다룰 수 있다.

```bash
# uvx가 릴리스 wheel을 쓰게 한다. `imauth` 뒤에 오는 것은 모두 CLI 인자다
WHL=https://github.com/lowapple/imauth/releases/download/v0.12.0/imauth-0.12.0-py3-none-any.whl

export IMAUTH_URL=localhost:6100
export IMAUTH_API_KEY=<key>

uvx --from "$WHL" imauth login --platform naver        # 로그인 이벤트 스트리밍 (JSON)
uvx --from "$WHL" imauth validate --platform naver     # 로그인 상태면 exit 0, "verified"는 provider가 응답했는지 알려 준다
uvx --from "$WHL" imauth connections                   # 모든 플랫폼의 상태
uvx --from "$WHL" imauth fetch-page --platform naver --url <글 URL> --out post.html
uvx --from "$WHL" imauth fetch-attachment --platform cineaste --url <첨부 URL> --referer <글 URL>
uvx --from "$WHL" imauth --help                         # 전체 명령 목록
```

`--server` / `--api-key` 플래그는 `IMAUTH_URL` / `IMAUTH_API_KEY` 환경 변수보다
우선한다. `creds-save`에서는 비밀값이 셸 기록에 남지 않도록 `--password`보다
`IMAUTH_CRED_PASSWORD`를 쓰는 편이 좋다.

### TypeScript

```bash
npm install   # sdk/typescript/에서 실행
```

## Provider 온보딩 기록기

imauth가 아직 지원하지 않는 provider를 추가하기 전에 실제 로그인 화면을 기록한다.
기본으로는 격리된 headed Chromium 브라우저가 열린다.

```bash
./scripts/provider-record \
  --url https://nid.naver.com/nidlogin.login \
  --domain naver.com
```

설치된 Rust CLI도 같은 명령을 제공하고 기록기를 내장하고 있어서, 소스 checkout이
없어도 된다.

```bash
imauth provider record --url <https-login-url> --domain <provider-domain>
```

Node.js와 npm이 필요하다. 처음 쓸 때 CLI가 Playwright 1.62.1과 Chromium을 담은
버전별 사용자 캐시를 만든다. 이 캐시는 저장소 밖에 있다. 로그인 상태를 하나씩
거치면서 `checkpoint <name>`을 남기고 마지막에 `finish`를 쓴다. `abort`를 쓰면
미완성 기록이 남는다. 기존 imauth/Chrome 세션을 관찰하려면
`--cdp-url http://127.0.0.1:9222`를 넘긴다. 비대화형 smoke 점검에는
`--headless --auto-finish`를 쓸 수 있다.

기록은 `datasource/records/<domain>-<timestamp>/`에 저장된다. 표준 기록은 일부러
작게 만들고 정제된 내용만 담는다. HTML 체크포인트, 쿠키/스토리지 상태, HAR,
콘솔 경고/오류, first-party JavaScript URL/해시 목록이 그 내용이다. 자동 smoke
점검은 마지막 체크포인트 하나만 남긴다.

`--deep`은 이 근거로 인증 버그를 설명할 수 없을 때만 쓴다. deep 모드는 gitignore
대상인 `raw/` 디렉터리에 원본 값, 스크린샷, JavaScript 본문, Playwright trace를
추가로 기록한다. Git에 올릴지 검토할 대상은 정제된 산출물, manifest, report,
redaction report뿐이며, 그것도 수동 검토 뒤 `readyForGit`이 true일 때만이다.
자격 증명과 2FA 값은 브라우저에만 입력한다.

## 개발

Provider 온보딩 근거 요구 사항은
[`.imrule/AGENTS.md`](.imrule/AGENTS.md)에서 관리한다.

clone한 뒤 `make install-hooks`를 한 번 실행한다. pre-commit 훅은 `make quality`를
실행하며, 이 명령은 Rust, Python SDK, TypeScript SDK의 lint와 포맷을 검사한다.
`make test`는 Rust workspace와 Chrome runtime supervisor 테스트를 실행한다. pytest를
먼저 설치하거나, `make test-chrome-runtime`으로 supervisor 테스트만 실행한다.
