# Bitwarden과 Browser Use 로그인 설계

imauth가 기존 로그인 브라우저에서 인증하고 세션 저장까지 담당한다. Browser Use가 생성한 별도 브라우저는 호출자 권한으로 imauth에서 필요한 세션을 받아 대상 사이트에 적용한다. 로그인 성공 후 imauth가 로그인 브라우저를 닫으므로 현행 수명 주기로는 같은 탭을 인계할 수 없다. 같은 탭이 필수라면 별도로 호출자 소유 브라우저의 연결과 반환 계약이 필요하다.

1. 서버 운영자가 로컬 `bw` 프로필에 자체 호스팅 주소를 지정하고 vault를 잠금 해제한다. imauth는 서버 설정에 등록된 provider와 item UUID로만 조회한다. 호출자가 vault 주소나 item ID를 넘기는 인터페이스는 제공하지 않는다.
2. imauth는 provider가 지정한 HTTPS origin과 로그인 폼을 확인하고 자격증명을 입력 및 제출한다. 자격증명과 CLI 원본 출력은 모델, gRPC 응답, 로그에 포함하지 않는다. 잠긴 vault, 미등록 항목, 예상과 다른 origin, 추가 인증이 필요한 경우에는 기존 viewer를 사용한다.
3. 로그인 결과를 기존 provider 판정과 세션 저장 경로로 처리한다. Browser Use 통합 코드가 필요한 쿠키만 해당 브라우저에 적용하고 대상 페이지에서 인증 상태를 확인한다. 모델에는 로그인 결과만 전달한다.

## 검증 순서

- 로컬 `bw` 실행 및 임시 CLI 프로필에서 테스트 서버 주소 설정과 잠금 상태 확인.
- Browser Use의 로컬 CDP 연결로 동일 Chromium의 기존 탭과 인증 상태를 읽는지 확인.
- 구현 후 imauth 통합 테스트에서 정상 입력, 잠긴 vault, origin 불일치, 추가 인증, 세션 저장 및 Browser Use에서의 후속 탐색을 확인.
- 실제 자체 호스팅 vault와 Munpia를 사용한 검증에는 서버 접근과 잠금 해제된 CLI 프로필, 등록된 테스트 항목이 필요하다.

## 로컬 재현

`CHROME_BIN`을 설치된 Chrome 실행 파일의 절대 경로로 지정한 뒤 다음을 실행한다.

```sh
uv run --no-project --with browser-use==1.0.9 scripts/check-browser-use-cdp.py
```

테스트는 임시 프로필을 사용한다. 로컬 HTTP fixture가 먼저 인증 쿠키를 설정하고 Browser Use가 CDP로 기존 탭에 연결해 인증 상태를 확인한다. 세션 전달 구현에서는 기존 `SessionService.GetCookies`의 플랫폼 및 도메인 필터를 활용한다. 이 CDP 테스트와 별도로 새 브라우저에 쿠키를 적용하는 통합 검증이 필요하다.

## 검증 결과

- Bitwarden CLI 2026.11.1은 격리된 프로필에서 지정한 서버 주소를 저장했고 `bw status`는 그 주소와 `unauthenticated` 상태를 반환했다. 예약된 `.invalid` 주소를 사용했으므로 실서버 연결과 vault 조회는 검증 범위 밖이다.
- Browser Use 1.0.9는 `Browser(cdp_url=…)`로 로컬 Chromium에 연결했다. Browser Harness를 통해 기존 탭을 찾아 요청을 보냈고, Chromium이 연결 전에 받은 HttpOnly 쿠키로 인증된 응답을 받았다.

- 별도 임시 Chromium 프로필로 동일 쿠키를 전달하는 테스트도 통과했다. 대상 프로필에서 전달 전에는 미인증, 전달 후에는 인증 응답을 받았고 HttpOnly 쿠키는 페이지 JavaScript에서 읽을 수 없었다. 테스트는 로컬 fixture의 쿠키를 사용하며 imauth gRPC 호출은 포함하지 않는다.

- 자체 호스팅 vault 검증에서 사용자가 새 CLI 프로필로 로그인한 직후 `bw status`가 `unlocked`를 반환했다. 같은 셸에서 추가 `bw sync` 없이 `bw list items --url https://www.munpia.com --nointeraction`을 실행해 사용자명과 비밀번호가 있는 항목 1건을 확인했다. 이 확인에서는 항목의 내용과 세션 키를 출력하지 않았다. 이전 프로필에서 발생한 복호화 오류의 원인은 확인되지 않았다.

## 실제 Munpia 검증

`--munpia-preflight`는 Browser Use로 실제 로그인 페이지에 접속해 URL, 폼, 제출 대상을 검사한다. `--munpia-live`는 잠금 해제된 CLI 세션으로 일치하는 항목 하나를 조회해 임시 Chromium에서 폼을 한 번 제출한다. 홈페이지 이동과 TOKEN 발급을 확인한 후, 같은 브라우저의 새 탭에서 로그인 URL이 홈페이지로 리다이렉트되는지 확인한다. 이 테스트는 브라우저와 vault 연결의 검증이며 imauth gRPC는 호출하지 않는다.

```sh
CHROME_BIN='/Applications/Google Chrome.app/Contents/MacOS/Google Chrome' \
  uv run --no-project --with browser-use==1.0.9 scripts/check-browser-use-cdp.py --munpia-live
```

로컬 세션 재사용 및 별도 프로필 쿠키 전달과 실제 Munpia 폼 사전 확인은 통과했다. 실제 자격증명 제출은 잠금 해제된 CLI 세션이 있는 사용자 터미널에서 실행해야 한다.

실제 제출에서 Munpia가 POST에 HTTP 302를 반환했고, 브라우저 주소는 `/memberPasswordChange`로 바뀌었다. Chrome은 제출된 비밀번호가 노출된 것으로 확인됐다는 경고를 표시했다. 홈페이지와 새 탭 인증은 이 실행에서 확인하지 못했다. 스크립트는 이제 해당 변경 경로를 별도의 사용자 조치 결과로 보고한다.

후속 검증에서는 정확한 Munpia 비밀번호 변경 페이지에서 화면에 표시된 `다음에 변경하기` 버튼을 한 번 선택하고 홈페이지 이동, TOKEN, 새 탭의 인증 상태를 확인한다. 일치하는 컨트롤이 없거나 여러 개면 사용자 조치 결과를 반환한다.

최신 실로그인 실행의 종료 코드는 0이었다. 이는 Bitwarden 항목 조회, Munpia 홈페이지 이동 및 TOKEN 확인, 같은 Chromium의 새 탭에서 로그인 URL의 홈페이지 리다이렉트 확인을 통과했음을 뜻한다. 종료된 터미널의 출력은 보존되지 않아 이 실행에서 비밀번호 변경 화면이 다시 표시됐는지는 확인할 수 없었다. 별도의 로컬 검증에서 해당 화면의 단일 `다음에 변경하기` 컨트롤 선택과 다른 origin 및 중복 컨트롤 차단을 확인했다.

## imauth 서버 연동

서버 이미지에는 `bw`가 포함된다. 직접 설치하는 경우 서버 실행 환경의 PATH에 `bw`를 둔다. 자체 호스팅 주소가 설정된 전용 CLI 프로필을 `BITWARDENCLI_APPDATA_DIR`로 지정한다. 잠금 해제 세션은 `IMAUTH_BW_SESSION_FILE`이 가리키는 파일이나 `BW_SESSION`으로 전달한다. 서버 TOML에는 로그인에 사용할 항목 UUID만 설정한다.

```toml
[bitwarden.items]
munpia = "00000000-0000-0000-0000-000000000001"
instagram = "00000000-0000-0000-0000-000000000002"
cineaste = "00000000-0000-0000-0000-000000000003"
novelpia = "00000000-0000-0000-0000-000000000004"
```

등록된 Munpia, Instagram, Threads, Cineaste, Novelpia 로그인에서 imauth가 해당 사이트의 로그인 폼을 인식하면 자동으로 입력한다. Munpia 비밀번호 변경 화면은 `다음에 변경하기`를 처리한다. Cineaste는 로그인 폼이 Cloudflare Turnstile 봇 검사 뒤에 나타나므로, 폼이 나올 때까지 Turnstile 체크박스를 8초 간격으로 두 번까지 누르고 폼이 나오면 입력한다. "자동로그인" 칸은 `cineaste.js`가 켠다. 그림 퍼즐, reCAPTCHA, 두 번 눌러도 남는 봇 검사는 viewer로 넘긴다. Novelpia는 `#member_login_modal` 대화상자 안의 `#login_box` 폼(`email`, `wd`)이 열릴 때까지 기다렸다가 입력한다. 이메일 로그인은 늘 `AUTOLOGIN`을 발급한다. 자동 입력이 켜진 provider의 로그인 페이지에는 `submission.js`를 등록한다. imauth가 폼을 제출하면 그 다음 문서 하나에서만 `alert()`를 막고 문구를 기록하며, 세션 쿠키가 없으면 imauth는 이를 거절로 보고 viewer로 넘긴다. Novelpia는 로그인에 성공해도 환영 `alert()`를 띄우므로 세션 쿠키가 있으면 성공으로 본다. 그누보드(`login_check.php`)처럼 틀린 비밀번호를 `alert()`로 알리는 사이트에서 viewer 화면이 대화상자에 막히지 않게 하려는 것이다. 사용자가 직접 제출한 로그인은 원래 대화상자를 그대로 본다. TOTP 자동 입력은 등록된 항목에 OTP가 설정돼 있으면 시도한다. 같은 origin에서 `autocomplete="one-time-code"` 입력과 단일 제출 버튼이 있는 POST 폼을 인식하면, 필요한 시점에 `bw get totp`로 코드를 받아 한 번 제출한다. 잠긴 vault, 미지원 폼, CAPTCHA, 기타 확인 단계는 기존 viewer로 전달한다.

Browser Use의 로컬 Browser Harness가 연결된 컨텍스트에서 다음처럼 호출할 수 있다. `open_viewer`는 인증된 사용자에게 접근 URL을 보여주는 애플리케이션 콜백이다.

```python
from browser_harness.helpers import cdp
from imauth.browser_use import login_and_restore
from imauth.models import Platform

login_and_restore(client, Platform.MUNPIA, cdp, open_viewer)
```

`login_and_restore`는 저장된 imauth 세션을 먼저 검사하고, 유효하면 Browser Use에 바로 적용한다. 유효한 세션이 없으면 imauth가 Bitwarden 로그인 또는 viewer를 거쳐 새 세션을 저장해 전달한다. 새 로그인이 필요한 경우 `force_login=True`를 지정한다.

### Compose 배포

`docker-compose.bitwarden.yml`을 기존 Compose 파일과 함께 적용한다. 서버만 Bitwarden이 포함된 이미지로 교체하며 기존 Chrome과 viewer 구성을 사용한다. `IMAUTH_BITWARDEN_IMAGE`에는 검증한 이미지 태그를, `IMAUTH_BITWARDEN_DIR`에는 전용 절대 경로를 지정한다.

- `profile/`은 서버 사용자만 접근 가능한 쓰기 가능한 CLI 프로필이다.
- `runtime/config.toml`에 `[bitwarden.items]`를 둔다. 기존 서버가 별도의 TOML로 설정돼 있으면 같은 파일에 기존 설정을 포함한다.
- `runtime/session`에 잠금 해제 세션 한 줄을 저장한다. 파일은 서버 사용자만 읽을 수 있게 만들고 새 세션으로 교체할 때 같은 디렉터리에서 원자적으로 바꾼다. 서버가 각 `bw` 실행 시 파일을 읽으므로 이 교체에 재시작이 필요 없다.
