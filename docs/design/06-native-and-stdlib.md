# 06. 네이티브 연동 · 표준 라이브러리

규범은 매뉴얼 언어 명세(`manual/reference/language/`)이고, 이 문서는 결정의 기록이다.

## 내장 함수 연결 방식

- 내장 함수는 **손으로 감싼다.** fung 값 검사 → Rust 호출 → fung 값으로 변환.
- 인자 검사 등 반복 작업은 도우미 함수로 줄인다.
- 리플렉션 자동 연결은 쓰지 않는다 (구현 언어의 이름·타입·에러 방식이 새어 나오므로).
- **내장 함수도 fung 함수와 같은 호출 규약을 따른다.** 매개변수 목록(이름, 기본값, `...rest`)을 선언하고,
  위치·이름 인자·기본값·개수 검사는 VM이 한 곳에서 한다. `exec(cmd, cwd: d)`가 되는 이유이며,
  "내장 함수는 이름 인자가 안 된다" 같은 예외 조항을 두지 않는다 (배경 원칙 7).
  값에 따라 달라지는 기본값(예: 현재 디렉터리)은 `nil`로 받아 Rust 쪽에서 채운다.
- `exit(n)`은 프로세스 종료(`std::process::exit`)를 직접 부르지 않는다. VM 안에서 **종료 신호**로 올라가고(에러와 같은 경로, 호출 경로·메시지 없음),
  되감기가 `with`의 `release`를 모두 지난 뒤 `fung` 명령이 받아 그 코드로 끝낸다. 같은 프로세스 안의 테스트·REPL이 깨지지 않기 위해서다.

## 네 층: core · native · extras

| 층 | 뜻 | 언어 | 예 |
|------|------|------|------|
| **core** | 언어의 의미와 런타임. 없으면 다른 언어가 된다. "언어가 보장하는 값 연산"을 포함한다 | Rust | 렉서~VM, 값·에러, 태스크·채널, `exit`, `print`, `map`·`filter`·`fold`·`sort`, `split`·`join`, `int`·`str` |
| **native** (`_native.*`) | 바깥세상과의 다리. fung으로 **쓸 수 없는** 것, 또는 쓸 수는 있지만 **안쪽 루프라 성능이 나오지 않는** 것. 숨김, 최소 | Rust | `_native.fs`, `_native.path`, `_native.process`, `_native.json`, `_native.regex`, `_native.time`, `_native.net`, `_native.range`(prelude의 범위 함수가 `len` 없이 끝을 알게), `_native.arg`(fung으로 쓴 모듈의 인자 검사) |
| **extras (내장)** | core·native 위에 **fung으로** 쓴 것. 없어도 언어는 같지만 불편하다 | fung | `fs`·`path`·`cli`·`conc`·`http` 모듈, `fs.with_open`, `take`·`drop`·`zip`, `until` |
| **extras (프로젝트)** | 사용자 패키지. 같은 메커니즘(맨 경로 import), 의존성 관리는 추후 | fung | — |

- 기준: core는 "최소한 언어가 이 정도는 보장한다"; extras는 "core만으로 만들 수 있고(성능도 충분) 없으면 너무 불편해서 넣어 둔
  것"이며 **가급적 Rust를 쓰지 않는다**. native는 그 둘 사이에서 Rust가 꼭 필요한 좁은 다리다.
- **Rust native를 쓰는 때** (2026-10-14 확정): 가급적 쓰지 않되, **성능이 이유면 extras에서도** `_native.*`에 원시를 두고 fung은 얇게
  감쌀 수 있다. 글자 단위로 도는 파서(`json`)는 `split`·`join`을 core에 둔 것과 같은 이유로 Rust에 둔다. 경계는 측정으로 옮긴다.
- 우선순위(이름 해석): core > 내장 extras > 프로젝트 extras.
- 의존 방향: **core는 extras를 import하지 않는다.** fung으로 쓴 extras는 core의 prelude와 `_native.*` 다리만 쓴다. 내장 파일은
  `crates/fung-front/src/extras.rs`가 이름 → fung 소스로 담고(prelude 파일 목록 `PRELUDE_FILES`), `_native.*` 다리 표는
  `fung_vm::boot::NATIVE_MODULES` 하나다. 크레이트 의존은 `fung-cli` → `fung-vm` → `fung-front` 한 방향이고 앞단은 외부 크레이트가 0개다
  (`crates/fung-cli/tests/deps.rs`가 확인한다).
- 원소를 도는 함수(`map` `filter` `fold` `each` `sort` `find`…)와 문자열·변환 원시는 안쪽 루프라 core(Rust)에 둔다. 그 위의 조합
  (`take` `drop` `first` `zip` `pad_*` `is_ok`…)은 fung extras다(`sum`·`min`·`max`·`reverse`·`keys`·`values`는 2026-11-10 VA25에 비용 때문에 Rust로). 경계는 측정해서 옮길 수 있고 의미는 바뀌지 않는다(골든).
  측정으로 돌아온 예: `flatten`은 fung에서 리스트를 누적하면(`acc + x`) 제곱 시간이라 core에 남았다(M7.5 노트).
- fung extras의 인자 검사도 원시와 같은 에러를 낸다(F-4, 2026-11-08 VA7): 타입은 매개변수의 타입 표기(`n: int`)나 `_native.range`의 검사(`items`·`pad`), 개수와 모듈의 검사는 `_native.arg`(`count`·`positive`·`dur`·`list_of`·`str_map`·`token`·`headers`; 2026-11-10 SP18, prelude의 개수도 `_native.arg.count` 하나)로 E0403·E0506이고, 검사는 부작용 전에 한다(`with_open`은 열기 전에 `f`를 본다). 에러는 사용자가 부른 함수의 인자를 말한다. `fail`(E0803)은 쓰지 않는다.
- **내장 함수의 인자 타입은 표가 정하고, 틀리면 사용자 함수와 같은 E0403이다**(D165·D173, 2026-11-16, 사용자 결정). Rust로 쓴 내장 함수는 매개변수에 받는 타입을 적는다 모듈의 `_native.*` 함수도 같다(2026-11-16): `exec`의 `cmd`는 `list`, `fs.open`의 `mode`는 `sym`이고, 원소나 값이 틀린 것(문자열 아닌 원소, 모르는 모드)은 함수 안의 검사다. 표의 타입 검사가 함수 안의 값 검사보다 언제나 먼저다. 다른 함수의 인자를 대신 검사하는 `_native.arg`의 함수는 에러가 부른 쪽 매개변수의 이름을 말해야 하므로 타입을 적지 않는다. 소켓 값의 타입 `conn`·`listener`는 표에만 있다: `_native.net`은 사용자가 import할 수 없어(E0310) 타입 표기의 이름으로 만들지 않았다. 함수 레퍼런스의 시그니처는 이 표의 타입을 그대로 보이고 `manual.rs`가 같은지 지킨다.
  (`param("d").of("dur")`, `param("xs").of("list | range | receiver")`). VM이 내장 함수를 부르기 직전에 그 타입을 검사하고(`Native::check_args`, 사용자 함수의 인자 검사와 같은 문구와 같은 자리),
  같은 표가 `spec/builtins.txt`(`sleep(d: dur)`)를 거쳐 컴파일러로 가서 그 자리에 쓴 리터럴 인자를 실행 전에 잡는다. 표가 곧 검사라 둘이 어긋날 수 없다.
  fung으로 쓴 prelude 함수(`take`·`drop`·`zip`·`first`·`last`)는 타입 표기를 붙였다.
  - 전에는 Rust 함수가 저마다 검사해서 번호와 문구가 갈렸다: E0403이 약 95개, E0506 `cannot <동사> T`가 약 31개(동사 26가지: "cannot iterate over str", "cannot take the length of int" …).
    같은 실수(인자의 타입)가 사용자 함수에서는 E0403, 내장 함수에서는 둘 중 하나였고, 컴파일 때 잡으려면 함수마다의 문구를 표에 따로 적어야 했다. 한 규칙은 한 번호다.
  - 잃는 것: 풀어 쓴 동사 26가지. `for x in "ab"`도 `argument xs must be list | range | receiver, got str`로 말한다(`for`는 `map`·`each`의 설탕이라 같은 에러다, D143).
    보내는 끝을 순회에 넘겼을 때의 도움말(받는 끝을 쓰라)은 E0403에 그대로 붙는다.
  - 표에 적지 않는 것: 맵 키(`get`·`put`·`remove`의 `k`, `m[k]`와 같은 E0514). 변환(`int`·`float`·`sym`의 `x`)은 D173이 "각자의 규칙"이라며 함께 남겼으나 2026-12-31 D196이 표로 옮겼다(`int(x: int | float)`, `float(x: int | float)`, `sym(x: str | sym)`): 타입이 틀리면 E0403이고 리터럴이면 컴파일 때, E0513은 타입은 맞는데 바꿀 수 없는 값(`int(1e30)`, `sym("a b")`)에 남는다. E0513이 타입이 틀린 인자에 더하던 것은 도움말뿐이었다(D183의 대입 시험).
  - **표가 받는 타입은 본문도 받는다**(D196): 표에 타입이 없으면 "아무 값"인데, 본문이 그 값을 타입만 보고 거절하면 표와 본문이 어긋난 것이다. 시험 `vm/admit_tests.rs`가 인자마다 표가 받는 타입의 표본을 넣어 지킨다(표 → 검사 방향은 `a_builtins_parameter_types_are_checked_as_a_fung_functions_are`). 까닭이 있어 남는 넷은 그 시험의 허용 목록(`REFUSED`)에 이유와 함께 있다: 맵 키(E0514, D13), `json.stringify`의 `x`(E0513, D80), `atom`·`reset`의 `x`(E0708), `path.join`의 `...parts`(나머지 인자의 원소에는 표기가 없다, D161).
  - 수나 기간을 받고 글은 받지 않는 매개변수에 글을 넘긴 E0403에는 글을 읽는 함수를 알리는 도움말이 붙는다(`parse_int`·`parse_float`·`parse_dur`; `resolve::text_help`). 타입만 보고 정하므로 내장 함수와 사용자 함수가 같고, 컴파일 때와 실행 때가 같다. D147의 도움말(`int`·`float`에 글)이 이 규칙의 한 경우가 되었다.
    값이 정하는 검사(음수 개수, 빈 구분자, UTF-8, 원소의 타입)는 함수 안에 남는다: `sum(["a"])`·`flatten([1])`의 E0506은 그대로다.
  - **고침(2026-12-22 D180, 여덟 번째 점검 VA79, 사용자 결정): 함수가 인자의 원소에 거는 조건도 E0403이다.** `sum`·`flatten`의 원소 에러가 E0506에서 E0403이 되어 `from_bytes`·`exec`·`path.join`과 같아졌다(`nat::wrong_item`):
    ``argument `xs` must be a list, range or receiver of numbers, got a list holding str``(D193 전에는 `numbers or durations`). E0506은 연산자(단항 `-`, 펼침)에만 남는다.
    원소에 하는 연산이 제 규칙을 가진 것(`sort`의 E0501, `join`의 E0519, `filter`의 E0505, `group_by`의 E0514, `sum([1s, 1])`의 E0501)은 그 번호 그대로다. D165·D173(인자 에러는 E0403 하나)의 나머지였다.
  - 2026-11-16에 prelude를 했다. 모듈의 `_native.*` 함수는 아직 타입을 적지 않았다(대부분 이미 E0403을 스스로 낸다).
- 내장 extras 안에서 난 런타임 에러의 위치는 **사용자 코드의 가장 가까운 프레임**이다(사용자는 내장 파일을 열 수 없다). 호출 경로에는
  내장 프레임이 그대로 보인다. 로더가 내장 파일의 `Proto`에 `Builtin`을 표시하고 VM이 그것을 본다.
  사용자 코드가 꼬리 위치에서 부른 경우도 같다: 사라진 사용자 프레임을 내장 프레임이 기억한다(03 "꼬리 호출 최적화", L8). 교착 보고와 태스크의 `spawn` 자리도 이 위치를 쓴다.
- fung으로 쓴 extras는 실행 파일에 내장한다 (`include_str!`, `extras/*.fung`). 배포는 여전히 `fung` 하나.
- Rust 내장 함수가 사용자 람다를 다시 호출할 수 있어야 한다 (태스크별 VM 상태 분리로 가능).
- fung으로 쓴 모듈은 **import될 때** 컴파일한다 (prelude만 시작 시). 스크립트 시작 시간을 지키기 위해서다.

## 사용자 네이티브 확장

- 지금은 열지 않는다. 필요한 네이티브 기능은 fung 본체에 추가한다.
- `_native.*`도 사용자 코드(프로젝트 extras)에 열지 않는다 (2026-10-14 확정). 공개 모듈이 원시를 **같은 네이티브 함수 값으로** 재내보내므로
  (`read = _n.read`) 사용자 라이브러리가 `import fs`로 쓰는 것과 비용이 같다. 숨겨진 것은 정리를 강제하려고 감싼 `temp_dir`과
  HTTP 서버의 내부 도우미뿐이다. 열면 원시의 이름·인자가 공개 API로 굳는다.
- 외부 기능은 `exec` / `sh`로 다른 프로그램을 호출한다.
- 네이티브 플러그인(.so)은 쓰지 않는다 (Rust에는 안정된 ABI가 없어 같은 컴파일러 버전이 필요하고, 플랫폼마다 불안정).

## 에러 규칙

- **외부 요인으로 실패할 수 있는 것** (파일, 네트워크, 파싱) → `Ok` / `Err` 반환.
- **코드가 틀린 것** (타입 오류, 범위 밖 인덱스, 0으로 나누기) → 런타임 에러로 중단.
  `regex.replace`의 바꿀 글이 패턴에 없는 그룹을 가리키는 것(E0521, LB10), 잘못된 정규식·glob 패턴(E0515)과 모드에 맞지 않는 핸들 사용(쓰기로 연 핸들 읽기, E0520)도 코드가 정한 것이라 여기다(LB9, 2026-11-08, 사용자 결정; 전에는 glob과 핸들만 `Err 'invalid`였다).
- 변환 함수 `int`·`float`·`str`·`sym`은 잘못된 입력에 **런타임 에러** (코드 오류 취급). `int`·`float`는 수 사이만 바꾸고 글은 받지 않는다(D196부터 E0403: 받는 타입이 표에 있다; 도움말 `parse_int(s)!`):
  글을 읽는 것은 `parse_*` 하나다(2026-11-15 D147, 여섯 번째 점검 SP90; 11-13 D106이 까닭 없이 그대로 둔 `int(s)`·`float(s)`를 뒤집음. `int(s)`는 `parse_int(s)!`와 같은 일을 하는 두 번째 표기였다). 틀릴 리 없는 글은 `parse_int("5")! + 3`.
- **`sym(s)`로 만든 심볼은 해제되지 않는다**(전역 인턴 표, V10 2026-10-20). 외부 입력(요청 값 등)을 `sym`으로 바꾸면 메모리가 계속 는다(Erlang의 atom과 같다).
  바깥 값은 문자열 그대로 비교하거나, 정해진 몇 개의 이름만 `sym`으로 바꾼다.
  사용자 입력처럼 믿을 수 없는 문자열은 `parse_int(s)`·`parse_float(s)`가 `Ok`/`Err`로 돌려준다.
  문자열의 문법은 리터럴과 같다(01, 앞의 부호 `-`·`+` 하나 허용, 앞뒤 공백 거절; SP14, 2026-11-10 사용자 결정 D12): `parse_int`·`parse_float`·`parse_dur`가 한 규칙이다.
  정수는 진법 접두사도 받고 앞의 0(`"01"`)은 리터럴처럼 거절한다(설정에서 읽은 `"0755"`가 말없이 10진이 되지 않게; 도움말 `0o`). 실수는 소수점 양쪽 숫자·지수·숫자 사이 `_`이고 정수 꼴(`"42"`)도 받는다. 정수 꼴은 `.0`을 붙인 실수 리터럴로 읽어 범위가 실수의 것이다(2026-11-14 VA64: 전에는 정수 렉서를 거쳐 `"10000000000000000000"`을 정수 범위로 거절했다. 2^53을 넘으면 리터럴처럼 가장 가까운 실수).
  `.5`·`1.`·16진 실수·`inf`·`nan`·0으로 반올림되는 0 아닌 수(`"1e-400"`, D9)는 거부한다. 구현은 렉서의 숫자 판정을 그대로 쓴다(`prelude/convert.rs` `literal`).
  명령 출력처럼 끝에 줄바꿈이 붙을 수 있는 글은 먼저 `trim`한다. 에러 문구는 입력을 따옴표로 보인다(`not an integer: " 1"`).
  "이 문자열은 숫자여야 한다"(단언)와 "숫자인지 확인한다"(검사)를 이름으로 구분한다.
- 사용자 코드가 "여기 오면 버그다"를 말할 때는 `fail(msg)`: 메시지와 함께 런타임 에러를 일으킨다.
  `x ~ fail("config.port is required")`처럼 `~`(와 `~!`)와 짝이 맞는다. (`panic`이라는 이름은 쓰지 않는다.)
- **닫힌 표준 출력·에러** (2026-10-18 정리): 표준 출력이나 에러에 쓰는데 읽는 쪽이 없으면(`fung run x | head -1`) 프로세스는 SIGPIPE(신호 13)로 끝난다.
  보고·종료 처리기 없이 어느 태스크에서든 끝나고(2026-11-11 D64부터는 쓰기 스레드가 그 줄을 쓰는 순간이라, 큐에 넣은 뒤 그 사이에 프로그램이 조금 더 갈 수 있다. 다른 스트림에 먼저 쓴 것은 죽기 전에 마저 쓴다), 부모가 SIGPIPE를 무시로 둔 채 띄웠어도 같다(파이프라인의 한 단계는 파이프라인이 끝나면 함께 끝나야 한다).
  신호로 끝나지 못하면 셸이 보여 줄 값 141로 끝난다. 다른 파일·자식 표준 입력·소켓에 쓰다 읽는 쪽이 없으면 에러 값이다.
- 표준 라이브러리 `Err`의 내용은 맵으로 통일한다: `kind`(심볼), `message`(사람이 읽는 문장), 그 외 상황별 필드.
  시간 초과·취소·닫힌 채널도 같다(2026-10-24, 전에는 `kind`뿐). 이 문서의 `Err 'k`는 `Err({kind: 'k, message: …})`의 줄임이다.
- `kind` 어휘 (처음 목록, 알파에서 추가):
  `'not_found` `'exists` `'permission` `'io` `'parse` `'invalid` `'timeout` `'closed` `'cancelled` `'error` `'exit` `'network` `'empty` `'full`(`recv_now`·`send_now`, L3)
- 운영체제 에러(errno) → `kind`는 표 하나를 `fs`·`exec`·`sh`가 함께 쓴다(2026-11-11 D70, `native/oserr.rs` `kind`): `ENOENT`·`ENOTDIR` → `'not_found`, `EACCES`·`EPERM` → `'permission`,
  `EEXIST`·`ENOTEMPTY` → `'exists`, NUL·잘못된 인자(`EINVAL`) → `'invalid`, 나머지 → `'io`. 전에는 `exec`가 시작 실패를 모두 `'not_found`로, `fs`가 `ENOTDIR`·`EINVAL`을 `'io`로 냈다.
  매뉴얼은 prelude "결과값"의 "실패의 종류" 표 한 곳에 적는다.

```
match fs.read(p):
  Ok(text)                     => ...
  Err({kind: 'not_found, ...}) => ...
  Err(e)                       => print(e.message)
;;
```

## prelude (1차안, 알파 버전에서 써보며 조정)

- 입출력: `print`, `eprint`, `write`, `ewrite`, `read_line`, `read_lines`, `dbg`
  - `print(a, b, …)`: 공백으로 이어서 한 줄에. 문자열은 따옴표 없이, 나머지는 리터럴 형태 (08).
  - `write(s)`·`ewrite(s)`: 문자열 하나를 줄바꿈 없이 그대로(2026-11-11 D73, LB49). 문자열만(E0403: 값은 `print`가 보인다). `print`·`eprint`와 같은 쓰기 스레드를 지나 순서가 지켜진다.
  - `read_line(file = nil)`·`read_lines(file = nil)`: `file`이 `nil`이면 표준 입력(`fung -e`에서도 같다), 파일 핸들이면 그 파일.
    `read_line`은 `Ok(줄)`, 끝이면 `Ok(nil)`, 닫힌 핸들이면 `Err({kind: 'closed})`. `read_lines`는 남은 줄 전부를 `Ok(리스트)`로.
    표준 입력은 필요할 때만, 한 번에 최대 64 KiB(Linux 파이프 버퍼 크기)를 읽는다. 그래서 같은 입력을 이어 읽는 다른 프로세스
    (`{ fung a.fung; cat; } < file`의 `cat`)는 fung이 읽어 간 버퍼 뒤부터 받는다.
- 타입·변환: `type_of`, `int`, `float`, `str`, `sym`, `sym_name`, `parse_int`, `parse_float`, `parse_dur`
  - `sym_name(s)`: 심볼의 이름을 문자열로(`sym`의 반대, 2026-11-10 SP26·D15). `str('ok)`는 보이는 모양 `"'ok"`다.
  - `parse_dur(s)`: 기간 리터럴 문법(`1h30m`, `500ms`, `-5s`, `+5s`)을 `Ok(dur)`/`Err 'parse`로 (2026-10-14). `--timeout 30s` 같은 옵션용. 앞뒤 공백은 다른 `parse_*`처럼 거절한다(SP14, 2026-11-10: 전에는 받았다).
- 컬렉션: `len`, `map`, `try_map`, `filter`, `fold`, `each`, `sum`, `min`, `max`, `sort`, `sort_by`, `reverse`, `zip`, `first`, `last`, `take`, `drop`, `find`, `any`, `all`, `unique`, `flatten`, `group_by`, `keys`, `values`, `pairs`, `get`, `put`, `merge`, `remove`, `chars`
  - `contains`·`is_empty`는 없앴다(2026-11-15 D148, 여섯 번째 점검 SP90): `x in c`, `len(x) == 0`과 같은 일을 하는 낱말만 바꾼 함수였다. 11-11 SP51은 "파이프·함수를 넘기는 자리용"이라 남겼지만 그 쓰임은 한 번도 없었다.
    `len`은 튜플을 받지 않는다(D153, SP94): 튜플은 패턴과 비교로만 다룬다.
  - `each(xs, f)`: 부수효과용 순회, `nil` 반환 (`for`는 리스트를 만든다).
  - `zip(xs, ys)`: 받는 끝에서는 짝지을 만큼만 꺼낸다(2026-11-14 VA65·D119, 11-13 D105를 넓힘). 다른 쪽이 리스트든 범위든 그 개수까지 받고 나머지는 채널에 남는다. 받는 끝 둘이면 번갈아 받고 처음 닫힌 데서 멈춘다(앞쪽에서 받은 값 하나를 잃을 수 있다).
    전에는 리스트 옆에서만 그랬고 범위나 받는 끝 옆에서는 닫힐 때까지 받아(`zip(rx, 0..1)`이 나머지를 버리고, 열린 채널이면 돌아오지 않음) 예외 문장이 있었다. 범위의 개수는 `_r.slice`로 정수가 셀 수 있는 만큼 잘라 세므로 왼쪽의 넓은 범위도 E0503이 아니다.
  - `chars(s)`, `pairs(m)`, `keys(m)`, `values(m)`: 문자열과 맵을 순회 가능한 리스트로 (02).
  - `flatten(xs)`: 원소마다 리스트·범위를 한 겹 펼친다. 다른 원소는 E0403(2026-12-22 D180; 전에는 E0506: LB55·SP48, 2026-11-11, 사용자 결정 D77: 전에는 그대로 두어 `map` 뒤의 "어떤 때는 리스트, 어떤 때는 값"인 실수를 숨겼다).
    범위는 "함수의 입력으로만 리스트처럼" 쓰인다(연산자 자리에서는 리스트가 아니다).
  - `sum(xs)`: 수만(2026-12-31 D193: 빈 합 `0`이 기간이 아니라서 기간의 합이 빈 입력에서만 `0s`가 아닌 `0`이 되었다. 기간은 `fold(ds, 0s, (a, d) => a + d)`). 그 전에는 수와 기간만(LB60, 2026-11-11, D82). 문자열·리스트 등은 E0403(D180; 전에는 E0506. `join`·`flatten`과 겹치고, 빈 입력의 `0`이 타입을 바꿨다).
- 문자열: `split`, `join`, `trim`, `trim_left`, `trim_right`, `upper`, `lower`, `replace`, `starts_with`, `ends_with`, `index_of`, `pad_left`, `pad_right`, `repeat`, `lines`,
  바이트(L4): `byte_len`, `bytes`, `from_bytes`, `is_utf8`
  - `upper`·`lower`: 유니코드 기본 대소문자 변환(전체 매핑). 길이가 바뀔 수 있고(`ß` → `SS`) 단어 끝 시그마는 `ς`.
  - `replace`의 빈 `old`와 `trim`의 빈 `cut`은 E0403(LB50, 2026-11-11, D74: `split`의 빈 구분자·`pad`의 빈 채움과 같이). `regex.split`의 빈 매치는 엔진 규칙이라 둔다.
  - **찾을 글은 비어 있을 수 없다**(규칙 하나, E0403 `must be a non-empty str`; VA66, 2026-11-14, 사용자 결정 D118): `split`의 `sep`, `replace`의 `old`, `trim`의 `cut`, `index_of`의 `sub`,
    `starts_with`의 `prefix`, `ends_with`의 `suffix`, 문자열의 `in`(`contains`; 인자 이름 `x`). 전에는 앞의 넷만 에러이고 세 술어는 빈 글에 `true`라 규칙이 갈렸다(`strings.md`가 `index_of`엔 "어디에나 있으므로 에러", `starts_with`엔 "언제나 참"이라 적었다).
    흔한 원인은 비어 있는 변수다(`starts_with(line, prefix)`의 `prefix == ""`가 모든 줄에 맞음). 리스트의 `in`은 원소 찾기라 해당하지 않는다(`"" in [""]`는 `true`).
  - `trim_left(s, cut = nil)`·`trim_right(s, cut = nil)`: `trim`의 한쪽 끝(2026-11-11 D73, `pad_left`·`pad_right`와 같은 이름 짝). 빈 `cut`은 E0403.
  - `index_of(s, sub)`: `sub`가 처음 나오는 **글자** 인덱스(`s[i]`·`len`과 같은 단위), 없으면 `nil`(2026-11-11 D73). 글자의 중간에서 시작하는 맞음은 세지 않는다. 빈 `sub`는 E0403.
  - `lines(s)`: 텍스트를 줄 리스트로 — `read_lines`와 같은 규칙(`\n` 구분, 줄 끝 `\r` 제거, 끝의 줄바꿈은 빈 줄을 만들지 않음).
    `split(s, "\n")`은 끝에 빈 조각을 남기므로 줄 나누기에는 `lines`를 쓴다.
  - `split(s, sep)`: 원소 수는 언제나 구분자 수 + 1이고 `join(split(s, sep), sep) == s`다. 빈 `sep`는 E0403(`must be a non-empty str`; VA20, 2026-11-10 사용자 결정 D18). 글자로 나누기는 `chars` 하나다.
- 결과값: `is_ok`, `is_err`
- 반복 패턴 (fung 코드, 00의 "상태가 있는 반복은 재귀" 보완): `until(x, f, pred)`, `iterate(x, f, n)` (`retry`는 `conc` 모듈)
- 에러·정리: `fail`, `with`(05·03)
- 동시성: `scope`, `supervise`, `spawn`, `await`, `cancel`, `timeout`, `channel`, `send`, `recv`, `send_now`, `recv_now`, `wait_closed`, `close`, `atom`, `deref`, `swap`, `reset`, `sleep`, `stop_signal`, `request_stop` (05). `fan_in`·`pmap`·`retry`는 `conc` 모듈
- 프로세스: `exec`, `sh`, `env`, `env_all`, `args`, `exit`
  - `args`: 진입 스크립트 뒤의 인자만 담은 **문자열 리스트** (prelude 값).
  - `env(name)`: 문자열 또는 `nil`. 있을 수 없는 이름(빈 이름, `=`·NUL이 든 이름)은 `exec`의 `env`처럼 E0403(2026-11-11 D76: 전에는 `nil`).
    환경 변수 이름의 검사는 하나다(2026-11-14 VA71-1·D132, 사용자 결정): `env`의 `name`과 `exec`·`sh`의 `env` 맵의 이름 모두 빈 것·`=`·NUL이 E0403이고 메시지의 조건도 같다(`process.rs` `var_name`). 전에는 `exec`의 이름에 든 NUL이 시스템의 거절 `Err('invalid)`였다. 값과 인자·`cwd`의 NUL은 그대로 `Err('invalid)`다. `env_all()`: 전체 맵(인자 수로 반환 타입이 바뀌지 않게 나눔, 2026-11-10 SP27·D32).
  - `exit(code = 0)`.

들어 있는지는 `x in c`로 묻는다(리스트·범위는 원소, 맵은 키, 문자열은 부분 문자열; 07 "포함 여부"). `contains`는 없앴다(D148).

## 모듈 (1차안, 알파 버전에서 써보며 조정)

| 모듈 | 내용 |
|------|------|
| `fs` | read, read_lines, write, append, list(`dir, full = false` — `full`이면 `dir`을 붙인 경로), glob, walk, exists, stat(`{name, size, is_dir, mtime}`, `mtime`은 지역 시간대의 `time`이나 `nil`; 2026-10-26 F-12), mkdir, remove, remove_all, move, copy, open, write_line, with_open, with_temp_dir (핸들은 prelude `close`로 닫는다, SP10) |
| `path` | join(이어 붙이고 정리, 뒤의 절대 경로가 앞을 지우지 않음), base, dir, ext(점으로 시작하는 이름은 확장자 없음), stem, abs. 모두 끝의 `/`를 무시한다: `dir("a/b/")`는 `a`(셸 `dirname`), `ext`는 `base`의 것이라 `stem + ext == base`(2026-11-08 LB19) |
| `cli` | `parse(argv, bools = [], values = [])` → `Ok({flags, rest})` / `Err({kind: 'invalid, message})`. 옵션은 늘 닫힌 집합(2026-11-11 D69): `bools`의 이름은 스위치(`--name`은 true, `=값`은 `true`·`false`만), `values`의 이름은 값 하나(`--name value`·`--name=value`, 값이 없으면 `Err`), 목록에 없는 `--이름`과 `-`로 시작하는 한 글자 옵션(`-` 하나는 위치 인자)은 `Err`. `--` 뒤는 전부 rest, 이름의 `-`는 `_`로. 목록의 이름은 옵션 이름 꼴(영문자·숫자·`_`·`-`, 영문자나 `_`로 시작)이고 두 목록에 겹치지 않는다(어기면 E0403). 명령줄은 바깥 입력이라 이름 없는 옵션·같은 옵션의 반복·스위치의 다른 값도 `Err`(2026-11-10 LB38, D29). 검사·변환은 보통 코드로 (fung으로 작성) |
| `json` | `parse(s)` → `Ok(값)` / `Err({kind: 'parse, line, col, message})`, `stringify(v, indent = nil)`. 아래 "JSON" 참고 (`_native.json`, M8) |
| `http` | `get(url, headers = {}, timeout = 30s, max_body = 64 MiB, redirects = 10)`, `post(url, body, headers = {}, timeout = 30s, max_body = 64 MiB, redirects = 10)`, `request(method, url, body = nil, headers = {}, timeout = 30s, max_body = 64 MiB, redirects = 10)`(`timeout`은 `dur | nil`), `serve(addr, handler, ready = nil, drain = 10s, reuse_port = false)`, `url_encode(s)` → 문자열(영문자·숫자·`-._~` 밖의 바이트를 `%XX`), `url_decode(s)` → `Ok(문자열)`/`Err 'invalid`(`+`는 그대로; 2026-11-11 D73, `_native.net`). 아래 "HTTP" 참고 (`_native.net` 위의 fung, `extras/http.fung`) |
| `conc` | `fan_in(s, rxs)`, `pmap(xs, f, limit = nil)`, `retry(f, times = 3, delay = 0ms)` (05, fung으로 작성) |
| `time` | `now()`, `monotonic()`, `parse(s, format = nil)` → `Ok`/`Err 'parse`, `format(t, format = nil)`, `utc(t)`, `local(t)`, `unix(t)`, `from_unix(n)`, `parts(t)`. `now()`는 `time` 타입 값 (02·07): `==`, `<`, `+ dur`, `time - time → dur`. 벽시계라 시스템 시각이 바뀌면 그 차도 바뀐다. `monotonic()`은 거꾸로 가지 않는 시계의 값을 `dur`로 준다: 기준점은 정하지 않고(지금은 프로세스 시작 무렵) 차만 뜻이 있으며, `sleep`·기한과 같은 시계라 잠든 시간은 세지 않는다. 경과 시간은 `monotonic()`의 차로 잰다(L10, 2026-10-27; 기각: `time` 값에 단조 값을 숨겨 싣기, 같은 순간의 `==`가 두 갈래가 된다). 아래 "시간 형식" 참고 (`_native.time`, M8) |
| `regex` | `is_match(s, pat)` → bool, `find(s, pat)` → 매치 맵 또는 `nil`, `find_all(s, pat)`, `replace(s, pat, repl)`, `split(s, pat)`, `escape(s)` → `s`만 맞는 패턴(UTF-8이 아닌 바이트는 `(?-u:\xff)`; 2026-11-11 D73). 아래 "정규식" 참고 (`_native.regex`, M8) |
| `math`, `random` | 아직 없음. `math` 후보: `abs`·`floor`·`ceil`·`round`·비트 연산(open-questions) |

- 파일·명령·네트워크 함수의 `Err({kind, message})`에서 운영체제가 말한 이유는 소문자 짧은 문장이다(6c-2). 흔한 것(`no such file or directory`,
  `permission denied`, `operation not permitted`, `file exists`, `not a directory`, `is a directory`, `directory not empty`, `invalid argument`,
  `no space left on device`, `broken pipe`, `connection refused` 등)은 fung이 정해서 어느 플랫폼에서나 같고, 드문 것은 운영체제의 문구를 소문자로 시작해 쓴다.
- `fs.exists(p)`는 `Ok(bool)`(SP16, 2026-11-10, 사용자 결정): 없을 때(`ENOENT`, 경로 중간이 파일인 `ENOTDIR`)만 `Ok(false)`, 그 밖의 실패(권한 등)는 `Err`. 볼 수 없는 경로를 "없음"으로 읽지 않게 한다. 링크는 따라간다(`stat`과 같은 기준, 가리키는 것이 없으면 `Ok(false)`).
- `fs`의 규칙(6c-2): `mkdir`는 위의 없는 디렉터리까지 만들고, 이미 디렉터리가 있으면 성공, 다른 것이 있으면 `'exists`.
  `mkdir("")`은 `'not_found`. `remove`는 파일·링크·빈 디렉터리 하나. `remove_all`은 없는 경로와 `""`에 성공하고, 루트(`/`)와 마지막 성분이
  `.`·`..`인 경로는 거절한다(쓴 것보다 많이 지우게 되므로). 링크는 `link/`처럼 써도 링크만 지운다.
  `move(from, to, overwrite = false)`는 이미 있는 것을 덮지 않는다(`Err 'exists`, 2026-10-24 F-11: 이름 충돌로 파일을 말없이 잃던 것). 확인과 옮기기는 운영체제의 no-replace 이름 바꾸기 하나로 하고(Linux `renameat2(RENAME_NOREPLACE)`, macOS `renamex_np(RENAME_EXCL)`, 못 쓰는 파일 시스템이면 하드 링크, 그다음 확인 후 이름 바꾸기), `overwrite: true`면 파일을 바꾼다(원자적 바꿔치기). 디렉터리는 어느 쪽이든 덮지 않는다(같은 디렉터리의 대소문자만 바꾸는 이름 바꾸기는 된다). 대상이 원본 자신이어도(같은 경로, 같은 파일의 다른 링크) 대상이 있는 것이라 `Err 'exists`다(2026-11-11 D78: 전에는 `Ok(nil)`; `copy`와 같다). `overwrite: true`면 바꿀 것이 없어 `Ok(nil)`.
  다른 파일 시스템(EXDEV)이면 파일은 같은 덮어쓰기 규칙으로 복사한 뒤 원본을 지운다(LB8, 2026-11-08, 사용자 결정; 셸 `mv`와 같다). 디렉터리·링크는 거절한다.
  `copy(from, to, overwrite = false)`도 같은 규칙이다(LB7, 2026-11-08, 사용자 결정: 말없이 파일을 잃는 이유가 `move`와 같다). 정규 파일만 복사하고(FIFO는 기한을 지킬 수 없어 거절, CC3), 내용은 흘려 보낸다(LB6). `list`·`walk`는 이름의 바이트 순서이고,
  `walk`가 읽지 못한 디렉터리는 그 경로로 에러가 난다. `glob`도 패턴이 들어가는 디렉터리를 읽지 못하면 그 경로로 에러다(LB18, 2026-11-08, 사용자 결정; 전에는 말없이 건너뛰었다). 없는 디렉터리는 맞는 것이 없을 뿐이다. `glob`의 `**`(이스케이프하지 않은 별표 둘)는 "모든 깊이"가 아니라 E0515다(도움말 `fs.walk`; 11-11 D68, 전에는 `*`와 같았다).

추후 후보: `csv`, `hash`, `base64`, `gui`

## JSON

- `parse`: object → 맵(**키 순서 유지**), array → 리스트, 소수점·지수 없는 숫자 → int(int64를 넘으면 `Err 'parse`), 그 외 숫자 → float,
  `null` → `nil`. 입력 뒤에 쓰레기가 남아도 `Err`. UTF-8이 아닌 입력은 그 바이트 자리의 `Err`(`invalid UTF-8`, L4). `line`·`col`은 1부터(열은 글자 단위, BOM도 한 글자).
  RFC 8259 그대로 읽고(6c-3), 엄격하다: 같은 키가 두 번 나오면(``duplicate key "a"``), 짝 없는 서로게이트(`\ud800`)도 `Err`. 공백은 스페이스·탭·LF·CR뿐.
  깊이는 10,000까지. 에러 위치는 문제가 있는 그 글자이고, 문구는 `unexpected character ']'`, `unexpected end of input`,
  `unexpected text after the value`, ``expected `,` or `]` ``, `invalid escape`, `control character in a string`, `invalid number`,
  `number out of range`, `nesting too deep (limit 10000)` 등.
- `stringify`: JSON에 있는 타입만(2026-11-11 D80): 맵·리스트·문자열·int·float·bool·nil. 심볼·튜플·시각·기간·함수·태그·범위
  등은 **런타임 에러** E0513(`cannot convert dur to JSON`, 코드 오류; 심볼·튜플·시각은 도움말로 `sym_name`·리스트·`time.format`). 전에는 튜플 → array, 심볼 → string, time → ISO 8601로 바꿔 주어 바꾸는 타입과 거절하는 타입의 선이 임의였다. UTF-8이 아닌 문자열(값·키)은 E0518(JSON 텍스트는 UTF-8, L4). `indent`는 `nil`(한 줄) 또는 1 이상의 들여쓰기 칸 수(0은 E0403, D80). 문자열은 RFC 8259에 필요한 것만 이스케이프한다(`"`, `\`, U+0020 미만; 6c-3).
  결과가 1억 글자를 넘으면 E0806.

## 정규식

- 문법은 Rust `regex` 크레이트의 것(RE2 계열, 6c-4): 역참조·전후방 탐색 없음, 대신 항상 선형 시간. `\d`·`\w`·`\s`·`\b`는 유니코드를 알아본다
  (Python 3와 같음, ASCII만이면 `(?-u:\d)`). 그룹 이름은 ASCII 글자·숫자·`_`이고 겹치면 안 된다.
- 대상 문자열은 바이트로 읽는다(L4, `regex::bytes`, 유니코드 모드). `.`과 유니코드 클래스는 유효한 UTF-8에만 맞고, UTF-8이 아닌 바이트에는
  맞지 않는다(02의 "바이트 하나 = 한 글자"의 예외). 그런 바이트를 찾으려면 `(?-u:\xff)`. 빈 매치는 글자 경계에서만 센다(UTF-8 글자 한가운데의 빈 매치는 버린다).
  패턴은 글이어야 한다(아니면 E0518).
- 매치 맵 `{text, start, end, groups, named}`. `start`·`end`는 **글자(룬) 인덱스**(02의 문자열 규칙; `s[start..end]`가 맞는다).
  `groups`는 캡처 그룹 리스트(전체 매치 제외, 안 잡힌 그룹은 `nil`), `named`는 이름 있는 그룹 맵.
- `find_all`·`replace`는 앞 매치 바로 뒤의 빈 매치를 세지 않는다. `replace`의 `repl`은 `$1`·`${name}`·`$$`(`$1a`는 이름 `1a`, 그래서 `${1}a`).
  `split`은 `split(s, sep)`처럼 빈 조각을 남기고, 문자열 맨 앞·맨 끝의 빈 매치로는 자르지 않는다(`split("abc", "")` → `["a","b","c"]`).
- 잘못된 패턴은 런타임 에러 E0515(코드 오류): ``invalid pattern `a(`: unclosed group``. 중첩은 250단계까지, 컴파일한 패턴은 128 MiB까지
  (넘으면 `pattern too large`; `\w{400}`은 들어가고 `\pL{1000}{1000}`은 넘는다). 빈 패턴으로 빈 문자열을 나누면 `[]`(`chars("")`과 같음; prelude `split`의 빈 구분자는 E0403). 컴파일한 패턴은 Rust 쪽에서 캐시한다. 별도 "컴파일된 regex 값" 타입은 없다.

## HTTP

**fung HTTP 약속** (2026-10-16). `_native.net`(소켓·TLS 원시 기능) 위의 fung 코드(`extras/http.fung`)가 지키는 동작이다.
약속 밖의 세부는 open-questions "Rust 구현: 정한 것과 남은 일"의 알려진 한계(HTTP, 소켓·TLS)에 있다. 학습 노트 `docs/notes/R4d-net-http.md`.

**클라이언트** (`get` `post` `request`)
- 응답을 받으면 상태 코드와 무관하게 `Ok({status, headers, header_lines, body})` (404도 `Ok` — "서버가 답했다"와 "요청이 실패했다"는 다른 일).
  전송 실패 `Err({kind: 'network, message})`, URL·스킴·주소·프록시 값의 문법(받은 `Location` 포함) `Err({kind: 'invalid, message})`, `max_body`를 넘는 응답 `Err({kind: 'io, message})`(2026-11-11 D70: 한도를 넘는 바깥 글, 11-10 D22; 전에는 모두 `'network`), 시간 초과 `Err({kind: 'timeout, message: "request to `<url>` timed out"})`.
  `body`는 문자열. 응답 `headers`의 키는 **소문자**, 같은 이름이 여럿이면 `", "`로 잇는다. 받은 헤더를 더하거나 빼지 않는다(2026-11-10 LB31: 전에는 `Pragma: no-cache`에서 `cache-control`을 지어냈고,
  HTTP/1.1의 `close`가 든 `Connection`과 틀을 정하는 `Transfer-Encoding`·`Trailer`, 조각 전송의 `Content-Length`를 뺐다).
  `header_lines`는 받은 헤더 줄을 받은 순서 그대로, 이름은 받은 대소문자 그대로 담은 `[(name, value)]`다(2026-11-10 LB26, 결정 D24, RFC 9110 5.3: `Set-Cookie`는 이으면 안 되는 헤더라
  맵만으로는 되살릴 수 없다). 값은 앞뒤 공백을 뗀 것, 접힌 줄은 공백 하나로 이은 것이다(맵과 같음).
- HTTP/1.1(RFC 9110·9112). 요청에 `Host`, `User-Agent: fung/<버전>`(사용자 값이 덮고, 빈 값이면 보내지 않음), 본문이 있으면 `Content-Length`.
  메서드는 **쓴 그대로** 보낸다(RFC 9110 9.1: 대소문자를 가림). 토큰이 아닌 메서드(빈 문자열 포함)는 E0403이다(2026-11-10 LB34, 결정 D27: 전에는 대문자로 바꿨고 빈 메서드는 `GET`이었다).
  토큰이 아닌 헤더 이름과 탭 밖의 제어 문자(CR·LF·NUL 등)가 든 헤더 값도 E0403이다(LB34, 스킴과 무관; 전에는 http(s)에서만 `Err 'network`): 값에 CR LF를 넣어 헤더 줄을 끼워 넣을 수 없다.
  사용자 헤더는 이름을 표준 대소문자로 바꾼 뒤 **맵 순서 그대로** 보낸다. 대소문자만 다른 이름 둘(`"x-a"`와 `"X-A"`)은 한 헤더라 E0403이다(LB34: 전에는 하나를 말없이 버렸다; 서버의 "답의 틀"과 같은 규칙).
  인자 검사(E0403)는 URL을 읽기 전, 무엇이든 보내기 전에 한다. 같은 이름이면 사용자 것이고, 비어 있지 않은 사용자 `Host`도 자동 값을 대신한다(다른 백엔드·가상 호스트 고르기; 리다이렉트가 다른 `host:port`로 가면 그 요청부터 버림).
  `Content-Length`·`Transfer-Encoding`·`Trailer`는 본문의 끝을 정하므로 언제나 클라이언트가 쓴다. URL에 사용자 정보(`user:pass@`)가 있고 `Authorization`이 없으면 `Authorization: Basic …`. 에러 문구의 URL은 비밀번호를 `***`로 가린다(해석하지 못한 URL도; 2026-10-26).
- 응답 본문은 `Content-Length`, `Transfer-Encoding: chunked`, 연결 닫힘까지 중 하나로 읽는다. `HEAD` 응답과 1xx·204·304는 본문 없음.
  HTTP/1.0 응답의 `Transfer-Encoding`은 틀이 깨진 것으로 `Err 'network`(``Transfer-Encoding in an HTTP/1.0 response``, RFC 9112 6.1; 2026-11-10 LB33: 전에는 그 헤더를 지우고 길이나 닫힘으로 읽었다; 서버의 400과 같은 규칙).
  https에서 "연결 닫힘까지" 본문은 close_notify로 끝나야 한다: TCP 끝만 오면 ``connection closed without TLS close_notify``로 `Err 'network`(2026-11-10 LB23, RFC 8446 6.1·RFC 9112 9.8;
  경로 위의 누구나 TCP 끝을 넣어 본문을 자를 수 있다). 길이를 아는 본문(`Content-Length`·chunked)은 레코드 사이의 TCP 끝도 끝으로 받는다(틀이 끝을 알려 준다).
  상태 줄은 `HTTP/1.x`와 100~599의 세 자리 숫자다(RFC 9112 4, RFC 9110 15; 2026-11-08 LB14: 전에는 `+20`·`999`·`HTTP/2.0`도 받았다). 아니면 `Err 'network`.
- **리다이렉트**(RFC 9110 15.4): 301·302·303 → `GET`(원래 `HEAD`면 `HEAD`), 본문 버림. 307·308 → 메서드·본문 유지.
  리다이렉트는 10번까지 따라가고 11번째는 `Err 'network`(`too many redirects (limit 10)`). 리다이렉트 응답의 본문은 읽지 않고 연결을 닫는다.
  첫 요청의 origin을 떠나면 `Authorization`·`Cookie` 같은 민감한 헤더를 그 뒤로 내내 버린다(LB2, 2026-11-08, 사용자 결정): 첫 요청의 호스트나 그 하위 도메인이 아닌 곳,
  다른 포트(쓰지 않았으면 스킴의 기본 포트 80·443으로 견줌, 그래서 http → https도), https에서 http로 내려가는 곳이다.
  전에는 호스트만 견주어 같은 호스트의 다른 포트(다른 프로그램일 수 있다)와 평문 http로 비밀값이 갔다. 같은 규칙인 도구가 많다(curl CVE-2022-27774 뒤).
  `Location`은 현재 URL 기준으로 푼다(RFC 3986 5.2). `Referer`는 붙이지 않는다(2026-11-10 LB24, 결정 D23: 이전 URL의 쿼리·조각에 비밀값이 있을 수 있고,
  클라이언트 라이브러리는 브라우저가 아니다; curl·Python requests와 같다). 필요하면 사용자가 헤더로 준다(다른 헤더처럼 그대로 간다).
- **프록시**(대부분의 HTTP 클라이언트가 읽는 환경 변수): `HTTP_PROXY`/`http_proxy`(http용), `HTTPS_PROXY`/`https_proxy`(https용), `NO_PROXY`/`no_proxy`(이름·하위 도메인·IP·CIDR, 포트 선택).
  `localhost`·루프백 주소는 거치지 않는다. CGI 프로그램(`REQUEST_METHOD`가 있음)에서는 `HTTP_PROXY`를 쓰지 않는다(요청의 `Proxy` 헤더에서 올 수 있다, "httpoxy").
  http는 절대 URL 요청, https는 `CONNECT` 터널(같은 `User-Agent`) 뒤 TLS.
  프록시 변수 값에 스킴이 없으면 http 프록시다(`http://`를 붙여 읽음). URL로 읽히지 않거나 호스트가 없는 값, 스킴 뒤에 `//`가 없는 값(`http:/proxy:3128`)은 그 프록시를 쓸 요청의 `Err 'invalid`(D70)
  ``invalid HTTPS_PROXY `…`: <이유>``다(2026-11-10 LB25: 전에는 말없이 직접 연결하거나 엉뚱한 호스트로 읽었다). 문구 속 값은 에러 URL처럼 비밀번호를 `***`로 가린다(읽히지 않는 값도). `NO_PROXY`·루프백으로 프록시를 쓰지 않는 요청은 영향이 없다.
  `Proxy-Authorization`은 프록시에만 간다(2026-11-10 LB30, RFC 9110 11.7.2): 사용자가 준 값(비어 있지 않으면)이 프록시 URL의 사용자 정보보다 앞서고(`Authorization`과 같은 규칙),
  http 프록시면 요청에 한 번, https면 `CONNECT`에만 쓴다. 프록시를 거치지 않는 요청에는 보내지 않는다.
  사용자 `Proxy-Authorization`도 다른 자격 증명처럼 리다이렉트가 첫 origin을 떠나면 그 뒤로 버린다(홉마다 프록시가 다를 수 있다: http와 https의 변수가 따로다). 그 뒤 요청은 프록시 URL의 사용자 정보를 쓰거나 보내지 않는다.
  빈 프록시 변수는 없는 것과 같지만, `SSL_CERT_FILE=`(빈 값)은 "있음"이라 빈 경로를 읽으려다 실패한다(크레이트 rustls-native-certs가 변수를 읽고, 운영체제 저장소만 읽는 길을 공개하지 않는다).
- **https**: 운영체제 루트 인증서, SNI, ALPN `http/1.1`, rustls의 검증(사슬 다음 이름). 인증서 오류는 `Err 'network`.
  `SSL_CERT_FILE`·`SSL_CERT_DIR`이 하나라도 있으면 **그 변수들이 가리키는 것만** 믿는다(운영체제 저장소 대신; L12, 두 운영체제에서 같은 뜻, "이 묶음만 믿어라").
  변수가 가리키는 곳을 읽지 못하면 이유가 그것을 말한다(``cannot read SSL_CERT_FILE `/x`: …``). 믿을 루트가 하나도 없으면
  `no root certificates found (set SSL_CERT_FILE)`이다(`scratch` 같은 작은 컨테이너; 루트를 실행 파일에 넣지 않는다, 신뢰 목록의 주인은 운영체제나 사용자).
- **연결**(L12): 이름의 주소가 여럿이면 두 계열(IPv6·IPv4)을 번갈아 놓고, 앞 시도가 250 ms 안에 되지 않으면 다음 주소도 시작해 먼저 된 연결을 쓴다(RFC 8305의 연결 부분,
  "Happy Eyeballs"). IPv6 경로가 막힌 곳에서 IPv4로 가 보지도 못하고 시간이 다 되지 않게 한다. 모두 실패하면 첫 에러. 이름 조회는 `getaddrinfo`라 중간에 끊을 수 없다:
  취소되면 바로 돌아오지만 조회 스레드는 해석기가 답할 때까지 남는다. 조회는 파일 일과 다른 줄에서 한 번에 8개까지 돈다(응답 없는 DNS가 파일 일을 세우지 않음).
- TLS 연결을 `close`하면 close_notify를 다 보낼 때까지 최대 1초 기다린다(바깥 기한·취소를 따름). `close` 없이 버린 연결은 보내지 않는다.
- 한 연결의 읽기와 쓰기는 각각 한 번에 하나다. 두 번째 읽는 쪽(쓰는 쪽)은 앞의 것이 끝나기를 줄에서 기다린다(줄 단위 읽기가 서로의 줄을 깨지 않게; 취소·기한에는 끊긴다).
  `set_deadline`은 이미 막혀 기다리는 읽기·쓰기에도 닿는다(기다리던 쪽이 깨어 새 기한으로 다시 본다).
  `set_deadline(c, d: dur | nil)`: `nil`이 기한 없음, `0s`는 지금(곧바로 기한 지남), 음수는 E0403(2026-11-10 LB39: 전에는 `0s`가 "기한 없음"이라 공개 `timeout`과 뜻이 반대였다).
- **`timeout`**: 기간, 연결·TLS 핸드셰이크·`CONNECT`·리다이렉트를 포함한 요청 전체 하나(따로 짧은 한도가 없다). prelude `timeout`과 같은 규칙으로 `d <= 0`이면 곧바로 시간 초과,
  요청 자신의 한도를 두지 않으려면 `timeout: nil`(2026-11-08 LB5, 사용자 결정: 전에는 `0s`와 음수가 "제한 없음"이라 같은 이름의 인자가 함수마다 반대 뜻이었다).
  안에서 `timeout` 범위(05)로 구현하므로 실제 기한은 바깥 기한과의 이른 쪽이다: `timeout(() => http.get(url), 1s)`은 1초에 바깥의 `Err({kind: 'timeout})`.
  `_native.net`의 `connect`·`start_tls`에는 기한 인자가 없다(범위의 기한이 이름 조회·연결·핸드셰이크를 끊는다).
- **에러 문구**: `cannot request `<url>`: <이유>`. 이유는 짧은 문구다: `connection refused`, `no such host`, `invalid URL: …`, ``unsupported scheme `ftp` ``,
  ``certificate is not valid for `host` ``, `unknown certificate authority`, `certificate has expired (valid until <시각>)`, `too many redirects (limit 10)`,
  ``invalid Location header `…`: …``, ``proxy `host:port`: …``(프록시에서 난 것), ``redirected to `url`: …``(리다이렉트 뒤의 요청에서 난 것).
- 압축을 요청하지 않는다: 본문은 언제나 서버가 보낸 그대로다.
- 취소되면 E0701.
- 응답 본문 상한은 요청별 `max_body`(바이트, 기본 **64 MiB**, L13; 넘으면 `Err 'io` ``response body longer than N bytes``, D70). "제한 없음" 값은 없다(메모리를 끝없이 쓰지 않음).
  SOCKS 프록시와 https 프록시 너머의 https는 지원하지 않는다(`Err 'network`). `http`·`https` 밖의 스킴인 프록시는 ``unsupported proxy scheme `foo` ``다(L13).
- **URL의 호스트**는 ASCII로 나간다(RFC 9110 7.2): 비ASCII 이름(그대로 쓴 것도 `%XX`로 쓴 것도)은 ``non-ASCII host `例え.jp` (write it in punycode, `xn--…`)``로 거절한다(IDNA는 하지 않음, L13).
  괄호 안은 IPv6 주소여야 한다(``invalid IP address `1:2` ``). 에러 문구의 URL은 조각(fragment)을 경로처럼 이스케이프하고, 사용자 이름의 UTF-8 이스케이프는 풀어 보인다.
- 서버가 요청을 다 받기 전에 답하고 닫아 쓰기가 실패해도, 답이 왔으면 그 답을 `Ok`로 준다(RFC 9112 9.6, 이른 413; L13). `CONNECT`의 답은 2xx면 모두 터널이다(RFC 9110 9.3.6).

**서버** `serve(addr, handler, ready: fn | nil = nil, drain = 10s, reuse_port = false)`
- 바인드 실패 `Err 'network`, 되면 **막힌 채로** 요청을 받는다. 끝나는 길은 둘이다 (L6).
  - **정지 요청**(05 "정지 요청과 신호": 첫 SIGINT·SIGTERM, `request_stop()`): 리스너를 닫아 새 연결을 그만 받고, 처리 중인 요청을 `drain`까지 마친 뒤
    남은 것은 취소하고(503으로 답함) `Ok(nil)`을 돌려준다. 정상 종료다(2026-10-24, 전에는 `nil`이라 `serve(…)!`가 정상 종료에 E0604였다).
  - **취소**(바깥 범위, `timeout`, `exit`): 기다리지 않고 곧바로 멈춘다.
- 안에서 범위를 연다. 연결마다 `supervise`의 태스크이고, 핸들러는 연결 안에서 다시 자기 태스크로 돈다. 그래서 `serve`가 돌아오면 남는 태스크가 없다.
- `addr`의 포트는 십진수다(`":8080"`). 이름 붙은 포트(`":http"`)는 풀지 않는다(``invalid port `http` (a port is a number)``): `/etc/services`가 없는 작은 컨테이너에서
  같은 스크립트가 달라지지 않게(L12). URL의 포트도 숫자뿐이다(RFC 3986).
- `reuse_port`는 바인드 전에 `SO_REUSEPORT`를 켠다. 같은 호스트에서 프로세스 여럿이 한 포트를 받을 때 쓴다(여러 코어를 쓰는 방법, 05). Linux는 연결을 나눠 주고, macOS는 받게만 한다.
  `ready`가 함수면 리스닝 직후 실제 주소(`"127.0.0.1:53121"`)로 한 번 부른다(`":0"`의 포트를 아는 길).
- 핸들러 `req => resp`. `req = {method, target, host, path, query, query_pairs, headers, header_lines, body}`.
  - `target`은 요청 줄의 요청 대상을 받은 그대로(이스케이프를 풀지 않음; 2026-11-10 LB27, 결정 D25: `%2F`와 `/`, 반복 키를 핸들러가 되살릴 길).
  - `path`는 쿼리를 뺀 경로의 `%XX`를 바이트로 푼 것. absolute-form 대상의 빈 경로는 `"/"`(RFC 9110 4.2.3; LB32), `CONNECT`의 authority-form은 경로가 없어 `""`, `OPTIONS *`는 `"*"`.
  - `host`는 absolute-form·authority-form이면 대상의 호스트(포트는 씀; RFC 9112 3.2.2: `Host` 헤더는 따르지 않음, 2026-11-10 LB32), 아니면 `Host` 헤더의 값, 둘 다 없으면 `nil`.
    대상의 호스트가 비었거나(`GET http:///x`) 사용자 정보가 있으면(`http://u@other/x`) 400이다(RFC 9110 4.2.1·4.2.4).
  - `query_pairs`는 쿼리를 `&`로 나눈 쌍 `[(name, value)]`를 받은 순서대로, 같은 이름도 모두(LB27, 결정 D25). 첫 `=` 앞이 이름(`=`가 없으면 값 `""`), `+`는 공백, `%XX`는 바이트로 푼다.
    쌍은 `&`로만 나누고 `;`는 보통 글자다(WHATWG form-urlencoded와 같음: `z=1;2`는 `("z", "1;2")`; 전에는 `;`가 든 쌍을 말없이 뺐다). 빈 조각(`a=1&&b=2`의 가운데)은 쌍이 아니다. 잘못된 `%` 이스케이프는 경로처럼 400(LB27: 전에는 그 쌍만 말없이 빠짐),
    쌍이 1만 개를 넘으면 400(2026-11-08 LB22, 사용자 결정: 전에는 말없이 `{}`).
  - `query`는 `query_pairs`의 맵: 같은 이름이 여럿이면 **마지막 값**(결정 D25; 전에는 첫 값).
  - `headers`는 소문자 키, 같은 이름은 `", "`로 이음, `host`도 있음(2026-11-08 LB4, 사용자 결정: 가상 호스트를 가르게). 받은 헤더를 더하거나 빼지 않는다(LB31).
  - `header_lines`는 클라이언트 응답의 것과 같은 모양(LB26, 결정 D24): 여러 줄의 `Cookie`(구분자는 `"; "`)를 `", "`로 잇지 않고 읽는 길.
  `resp`는 맵 `{status = 200, headers = {}, body = ""}` 또는 문자열(200, `text/plain; charset=utf-8`). 응답 헤더에 `Date`(IMF-fixdate, RFC 9110 5.6.7)와
  `Content-Length`가 붙고, 본문이 있는데 `content-type`이 없으면 `text/plain; charset=utf-8`.
- 답의 틀은 서버가 정한다(L13, RFC 9112 6): 핸들러가 `Transfer-Encoding`·`Trailer`·`Connection`을 넣거나, 본문 바이트 수와 다른 `Content-Length`를 넣으면
  잘못된 답이다(본문이 없는 답 — `HEAD`·204·304 — 의 `Content-Length`는 GET의 길이로 받는다). 이름이 대소문자만 다른 헤더 둘(`X-A`와 `x-a`)도, 토큰이 아닌 이름과 제어 문자(탭 밖)가 든 값도(2026-11-08 LB3: 전에는 말없이 빼거나 공백으로 바꿨고 NUL은 그대로 보냈다) 잘못된 답이다.
  상태는 200~599다: 핸들러는 마지막 답 하나라 1xx는 잘못된 답(2026-11-08 LB12: 전에는 1xx 뒤에 200을 붙였고 HTTP/1.0에도 1xx를 보냈다; 101은 연결 넘겨주기를 하지 않아서).
- 핸들러가 런타임 에러를 내면 500을 답하고 stderr에 한 줄(`http: handler failed: …`), 잘못된 답(다른 타입, `status`·`body`·`headers` 밖의 키(11-11 D67), 위의 틀 규칙)을 돌려주면 500과 `http: bad handler response: …`를 찍고 서버는 계속 돈다(종료 코드 무관).
  핸들러 안의 `exit`, 취소, `drain`을 넘긴 정지는 503이며 보고하지 않는다.
- 서버가 스스로 내는 답(형식 오류 400, 한도 413·431, 501, 505, 핸들러 실패 500, 503)은 표준 상태 줄, `Date`·`Content-Length`, 본문 `<코드> <이유 문구>\n`이다.
  431 뒤에는 쓰기 쪽을 닫고(`close_write`) 잠시 읽어 버린다: 클라이언트가 아직 보내는 중에도 답의 끝을 본다. HTTP/2 머리말(`PRI * HTTP/2.0`)에는 505다.
  이유 문구는 IANA HTTP 상태 코드 레지스트리의 것이고(418은 "(Unused)"라 빈 문구), 표에 없는 코드(`599`)는 빈 이유 문구(`HTTP/1.1 599 `)로 보낸다.
- 요청마다 **새 fung 태스크**에서 핸들러가 돈다(동시에 돌 수 있다; 공유 상태는 `atom`). 라우팅은 없고 `match req.path:`로 쓴다.
  예: `examples/api.fung`·`serve.fung`.
- 한도 (2026-10-14, 고정값; 2026-10-18 머리 한도 정리): 헤더를 10초 안에 보내지 않는 연결은 끊고, 요청 머리는 1 MiB(줄과 CRLF, 빈 줄 포함)·헤더 줄 500개까지(넘으면 431),
  요청 본문은 16 MiB까지(넘으면 413, 핸들러는 불리지 않음; `Expect: 100-continue`면 `100 Continue` 전에 413, LB16), 형식 오류는 400.
  `Transfer-Encoding`이 든 HTTP/1.0 요청은 틀이 깨진 것으로 400(RFC 9112 6.1, LB13), HTTP/1.0 요청의 `Expect`는 무시한다(RFC 9110 10.1.1, LB16).
  조각 전송 요청 본문도 받는다.
- 런타임 연동: 서버 루프는 fung 코드다(범위, `stop_signal`, `with`). 연결마다 태스크 하나이고, M:1 스케줄러(R1b) 뒤로 `spawn`이 실패하지 않아 내부 함수가 따로 없다.
- 연결마다 요청 하나라서 HTTP/1.1 응답에 늘 `Connection: close`가 붙는다. 응답 본문은 언제나 `Content-Length`로 보낸다.

**약속 밖**(지원하지 않는 것): 연결 재사용(keep-alive)·파이프라이닝, HTTP/2, 압축. 본문은 바이트 그대로 오간다(L4: 바이너리 본문도 된다).
URL의 경로와 쿼리는 요청 줄에 쓸 수 있는 글자(RFC 3986)와 올바른 `%XX`만 그대로, 나머지 바이트(공백·UTF-8·홀로 선 `%`)는 퍼센트 인코딩해 보내고(쿼리는 2026-11-08 LB1), 받은 경로·쿼리의 퍼센트 이스케이프는 바이트로 푼다. 헤더 값도 바이트 그대로다(HTTP/1.1의 obs-text).

## 파일 핸들

- `fs.open(path, mode = 'read, perm = nil)` → `Ok(file)` / `Err`. `mode`는 `'read` `'write` `'append`. `close(f)` → `Ok(nil)`, 이미 닫힌 핸들이면 `Err 'closed`(두 번째 `close`도).
- 새로 만드는 파일(`fs.write`·`fs.append`·`fs.open`의 `'write`·`'append`)의 권한은 0666에서 umask를 뺀 것이다(셸의 `>`·`>>`와 같음; 2026-10-18).
- `fs.write`는 정규 파일을 통째로 바꾼다(LB17, 2026-11-08, 사용자 결정): 같은 디렉터리의 임시 파일(`.<이름>.<pid>-<n>.tmp`)에 쓰고 `fsync`, 닫기 에러까지 본 뒤(L11) `rename`으로 덮는다. 실패하면 임시 파일을 지우고 원래 파일은 그대로다. `perm`이 없으면 있던 파일의 권한을 지키고, 링크는 가리키는 파일을 바꾼다(링크는 남음). 새 파일이 사용자에게 같은 파일이 아닌 경우(하드 링크가 여럿, 소유자·그룹이 다름, 정규 파일이 아님, 아직 아무것도 가리키지 않는 링크, 임시 파일을 만들 수 없는 디렉터리)는 그 자리에 쓴다. FIFO는 전처럼 직접, `fs.append`는 그 자리에. 옵션은 없다. `fung fmt`도 같은 함수(`native::fs::write_whole`)를 쓴다.
- 그 셋에 `perm = nil`(0부터 `0o777`까지의 정수, `'read`에는 E0403)을 주면 파일은 정확히 그 권한이 된다(2026-10-26 F-14, `install -m`과 같음):
  `perm`(umask를 뺀 것)으로 만들고, 쓰기 전에 연 파일에 `fchmod`한다. umask를 빼지 않고 이미 있는 파일도 바꾼다(지난 실행이 남긴 0644 임시 파일에 비밀값을 쓰지 않게).
  바꿀 수 없으면(남의 파일) 쓰지 않고 `Err 'permission`. 한계: 바꾸기 전에 다른 프로세스가 열어 둔 핸들은 막지 못한다. `fs.with_open`도 `perm`을 넘긴다.
- `fs.with_open(path, f, mode = 'read, perm = nil)`: 열고 `f(핸들)`를 부르고 **결과가 무엇이든** 닫은 뒤 그 결과를 `Ok`로 감싸 돌려준다 (fung 코드, 03).
  열기가 실패하면 그 `Err`. 열기가 실패할 수 있으므로 결과값이다(2026-11-12 D65, 05 "통과 함수의 `Ok`"; `fs.with_temp_dir`도 같다).
  람다 안의 `?`는 람다에서 `Err`를 돌려주는 것이므로 그대로 닫히고 `Ok(Err(e))`로 전달된다.
- `read_line(f)` `read_lines(f)`(prelude), `fs.write_line(f, s)` → `Ok(nil)` / `Err`. `write_line`의 `s`에 `\n`이 있으면 E0403(한 줄을 쓰는 함수, 2026-11-11 D79).
- `fs.open`은 디렉터리면 읽기로도 열 때 `Err 'io`(``is a directory``; 2026-11-11 D78: 전에는 열리고 첫 읽기에서 실패했다). `fs.walk`는 디렉터리에서만 시작한다: 파일이면 `fs.list`와 같은 `Err 'not_found`(``not a directory``), 디렉터리를 가리키는 링크는 `list`처럼 따라간다(D78: 전에는 파일 하나짜리 리스트였다).
- 핸들의 읽기·쓰기 버퍼는 64 KiB다. 쓴 줄은 버퍼가 차거나 `close`할 때 파일에 닿는다.
- **닫기의 에러를 보고한다** (L11, 2026-10-27): `close`·`write`·`append`·`copy`는 `close(2)`의 결과까지 본다. NFS처럼 닫을 때 쓰기를 보내는 파일 시스템에서
  할당량 초과·디스크 가득 참이 거기서야 나온다. `fsync`는 `fs.write`만 한다(위 LB17: 임시 파일을 `rename`하기 전에). `close`·`append`·`copy`는 하지 않는다(전원이 나가도 남는다는 약속은 옵션 후보).
  그 값(SP22, 2026-11-11 측정): 같은 파일 50개에 번갈아 2000번 쓰면 `fs.write` 0.6초, `fs.append` 0.08초(macOS APFS, `F_FULLFSYNC`가 아닌 `fsync`라 싸다). 실제 디스크의 Linux ext4에서는 `fs.write`마다 ms 단위가 들 수 있다. `close(2)`가 EINTR이면 닫힌 것으로 본다(다시 닫으면 남의 fd를 닫는다).
- **`close` 없이 버린 핸들**은 런타임의 닫기 스레드가 비우고 닫는다(`vm/closer.rs`). 실행 스레드가 멈춘 닫기(NFS)를 기다리지 않게 하려는 것이다.
  그래서 데이터가 파일에 닿는 때는 **정하지 않는다**: 버린 바로 뒤의 `fs.read`가 그 줄을 못 볼 수 있다. 프로그램이 끝날 때는 모든 닫기를 기다린다(데이터를 잃지 않음).
  그 비우기·닫기가 실패하면 돌려줄 값이 없으므로 표준 에러에 E0810을 쓰고 종료 코드를 1로 한다. 파일에 닿는 때와 에러를 다루려면 `close`나 `with_open`을 쓴다.
- **FIFO는 이벤트 루프로 읽고 쓴다** (L11): 정규 파일은 늘 "준비됨"이라 풀에서 하지만, FIFO의 읽기는 쓰는 쪽을, 쓰기는 읽는 쪽과 빈자리를 기다린다.
  그래서 FIFO(`stat`으로 판정, 링크는 따라감)는 `O_NONBLOCK`으로 열고 실행 스레드에서 읽고 쓰며, 막히면 그 fd에 주차한다. 기한·취소를 지키고, 준비된 바이트만 가져가므로
  취소된 `read_line`이 바이트를 잃지 않는다(받은 것은 핸들의 버퍼에 남는다). 풀 스레드를 쥐지 않으므로 버려진 읽기가 쌓여도 다른 파일 일이 줄에 서지 않는다.
  - 읽는 끝은 곧바로 열린다(막히는 `open`처럼 쓰는 쪽을 기다리지 않고, 첫 읽기가 기다린다). 쓰는 끝은 읽는 쪽이 열 때까지 기다린다(`ENXIO`이면 50ms마다 다시 연다).
  - FIFO에 쓴 줄은 곧바로 보낸다(버퍼에 모으지 않음). 읽는 쪽이 떠났으면 그 쓰기가 `'io`(broken pipe)다.
  - 읽기가 0바이트를 주는 것은 쓰는 쪽이 오기 전과 떠난 뒤가 같다. 쓰는 쪽을 본 뒤(데이터·EAGAIN, Linux는 epoll이 깨운 뒤)에만 끝으로 본다.
    macOS는 FIFO의 쓰는 쪽이 닫혀도 kqueue·poll 모두 알리지 않아 50ms마다 다시 본다. 그래서 macOS에서는 두 번 보는 사이에 열고 아무것도 쓰지 않고 닫은 쓰는 쪽을 보지 못하고 다음 쓰는 쪽을 기다린다.
  - macOS는 FIFO의 버퍼(8 KiB)에 남은 자리보다 큰 쓰기 하나가 조각으로 들어갈 때, 둘째 조각부터 읽을 준비를 알리지 않는다(kqueue·poll 모두. 막힌 `read`는 깬다).
    그래서 macOS에서 데이터를 받은 읽기는 이벤트 없이도 50 µs 뒤에 다시 보고, 아무것도 없을 때마다 그 간격을 배로 늘려 50ms에서 멈춘다(2026-11-11).
    쉬지 않고 쓰는 쪽은 바짝 따라가고, 쉬는 쓰는 쪽에는 열 번 남짓 본 뒤 50ms마다 본다.
  - macOS의 `/dev/fd/N`·`/dev/stdin` 등은 같은 열린 파일을 다시 여는 것이라(비차단으로 바꾸면 fung의 표준 입력도 바뀜) 정규 파일처럼 풀에서 한다.
  - 문자 장치·소켓 파일은 지금처럼 풀에서 한다(이벤트 루프 등록이 OS마다 달라 시험하지 못함).
- 닫힌 핸들에 읽고 쓰면 `Err({kind: 'closed})`. 핸들을 `with_open` 밖으로 돌려줘도 막지 않는다 — 쓰는 순간 `'closed`다.
- 핸들은 태스크 사이에 공유할 수 있다 (2026-10-14): 연산(`read_line`·`read_lines`·`write_line`·`close`) 하나하나가 핸들의 뮤텍스로
  직렬화되어 줄이 찢어지거나 섞이지 않는다. 어느 태스크가 어느 줄을 받는지는 정해지지 않는다("값은 공유, 연산은 원자적").

## 시간 형식

- 토큰 방식: `"YYYY-MM-DD HH:mm:ss"`
- 형식을 지정하지 않으면 ISO 8601 (`2026-10-12T22:45:00+09:00`). `print`·`str`도 같은 형식(소수 초는 0이 아닐 때만).
  `parse(s)`(형식 없음)는 RFC 3339를 엄격하게 읽는다(6c-3): `YYYY-MM-DDThh:mm:ss`, 소수는 `.`와 1~9자리, 끝은 `Z`나 `±hh:mm`(초가 있으면 `±hh:mm:ss`),
  `T`·`Z`는 대소문자 무시, 공백 구분과 한 자리 필드는 받지 않는다. 에러는 ``cannot parse `x` as a time: <이유>``(`month out of range`,
  `expected 2 digits for the hour`, `expected a month name like Oct` 등). 초는 0~59다: 윤초 `:60`은 RFC 3339가 허용하지만 받지 않는다(`second out of range`; 2026-11-08 LB20, 문서화).
- 기본 시간대는 컴퓨터의 로컬 시간대. 값은 시간대를 보존한다(`utc(t)`로 바꾼 값은 UTC로 찍힌다).
- 로컬 시간대는 C 라이브러리처럼 찾는다(6c-3): `TZ`가 없으면 `/etc/localtime`, `""`·`UTC`면 UTC, 앞의 `:`는 뗀다. 절대 경로는 그 파일, 상대 이름은
  `$TZDIR`(없으면 `/usr/share/zoneinfo`) 아래에서 찾고, 파일이 없으면 POSIX 시간대 문자열(`KST-9`, `EST5EDT,M3.2.0,M11.1.0`)로 읽는다. 다 실패하면 UTC이고,
  처음 쓸 때 표준 에러에 한 줄(``warning: TZ `garbage!!` names no time zone; times are in UTC``)을 쓴다(2026-11-08 LB20, 사용자 결정: 오타 하나가 시각을 말없이 바꾸지 않게).
- 토큰 (2026-10-14 확정): `YYYY` `YY`(파싱은 2000~2099) `MM` `MMM`(영문 월 약자 `Oct`) `DD` `ddd`(영문 요일 약자 `Sun`) `HH`(24시간) `mm` `ss`
  `SSS`(밀리초) `Z`(`+09:00`) `ZZ`(`+0900`). 오프셋 0은 두 토큰 모두 쓸 때 `Z`(기본 출력과 같은 모양)이고 읽을 때 `Z`·`z`도 받는다(2026-11-11 D71: 전에는 `+00:00`으로 쓰고 `Z`를 읽지 못해 기본 출력과 왕복하지 않았다). 파싱에서 영문 이름은 대소문자를 가리지 않고, `ddd`는 읽은 날짜의 요일과 다르면 `Err 'parse`(``weekday Mon does not match 2026-01-02 (Fri)``; LB36, 2026-11-10).
  목록에 없는 글자는 그대로 출력·그대로 기대한다. 긴 토큰부터 맞춘다. `parse`는 같은 토큰으로 자리수를 정확히 맞추고, 시간대 토큰이
  없으면 로컬로 해석한다. 12시간제·이스케이프는 보류.
  `parse`의 형식에는 연(`YYYY`·`YY`)·월(`MM`·`MMM`)·일(`DD`)이 모두 있어야 한다. 없으면 런타임 에러 E0403(2026-11-08 LB20, 사용자 결정: 시각은 한 순간이라 날짜가
  필요하다. 전에는 0000-01-01로 채워 지역 시간대의 지방 평균시 오프셋 `+08:27:52`가 붙었다). 시각 필드는 없으면 0이다.
  같은 필드(연·월·일·요일·시·분·초·밀리초·오프셋)를 두 번 쓰는 형식(`MM`과 `MMM`, `HH` 둘)도 E0403이다(LB36, 2026-11-10, 사용자 결정 D28: 전에는 마지막 값이 말없이 이겼다).
  `format`의 형식은 토큰이 하나 이상이고 `%`가 없어야 한다. 아니면 E0403(`%`면 도움말 "tokens are `YYYY`, …, not `%Y`")(SP25, 결정 D28: strftime 형식이나 `"hh:ii"`처럼 토큰 없는 형식이 말없이 그대로 찍혔다. `hh`는 토큰이 아니라 글자이므로 `"hh:mm"`은 받는다).
- `parts(t)` → `{year, month, day, hour, minute, second, weekday}`, `weekday`는 `'mon`…`'sun`.
- 범위와 오프셋(6c-3): 시각이 **보이는 날짜**(그 시간대의 벽시계)가 0000~9999년이다(LB37, 2026-11-10: 전에는 UTC로만 지켜 지역 시간대로 `10000-01-01T08:59:59+09:00`처럼 `parse`가 다시 읽지 못하는 글이 찍혔다).
  `from_unix`가 범위 밖이면 E0403, 산술이 넘으면 E0503, `utc(t)`·`local(t)`로 바꾼 시간대에서 범위 밖이면 E0403, 읽은 글이 범위 밖이면 `Err 'parse`(`time out of range`). 오프셋에 초가 있으면(1883년 전 뉴욕의 `-04:56:02` 같은
  지방 평균시) ISO 출력과 `Z`·`ZZ`가 초까지 쓴다. 숫자 오프셋으로 읽은 값은 쓴 그대로의 고정 오프셋이다.
- 지역 시간으로 읽은 벽시계 시각이 서머타임 경계에 걸리면(6c-3): 없는 시각(시계를 앞으로 돌린 빈틈)은 `Err 'parse`
  (``no such local time: the clocks skip it (daylight saving)``; 2026-11-11 D81: 전에는 빈틈만큼 뒤로 밀었다(`02:30` → `03:30`). 2월 30일을 거절하는 것과 같은 규칙),
  두 번 있는 시각(되돌린 구간)은 이른 순간이다.

## 명령 실행

```
exec(["mv", old, new])          # 인자 리스트. 쉘을 거치지 않음. 공백·특수문자 안전
exec(cmd, cwd: dir, env: {...}, stdin: s)   # 옵션은 이름 붙인 인자
sh("ls -la | grep .log")        # 쉘 기능이 필요할 때만 명시적으로
```

- 종료 코드 0: `Ok({out, err, code: 0, signal: nil})`
- 그 외: `Err({kind: 'exit, code, signal, out, err, message})`. 신호로 끝나면 `code: nil`, `signal: n`, 메시지 ``message: "`/bin/sh` was killed by signal 9 (SIGKILL)"``이고,
  종료 코드로 끝나면 `signal: nil`이다(LB28, 2026-11-10, 사용자 결정 D26: 전에는 `code: -1`과 "exited with code -1". 128 + n으로 바꾸지 않아 실제 종료 코드 137과 섞이지 않는다).
- `cwd`를 주면 `PWD`도 그 절대 경로다(`env`를 줘도; `env`의 `PWD`가 이긴다). 빈 `cwd`는 E0403. 쓸 수 없는 `cwd`의 이유는 ``working directory `/nope`: no such file or directory``(LB35).
- 출력(표준 출력·표준 에러)이 문자열 한도를 넘으면 읽는 중에 명령을 끝내고(취소와 같은 길) `Err({kind: 'io, message})`
  (``standard output of `yes` is longer than the string limit (100000000 characters)``; LB29, 사용자 결정 D22).
- `exec([...])!` 는 쉘의 `set -e`와 같은 효과.
- 시작하지 못하면 `Err({kind, message: "cannot run `<이름>`: <이유>"})`(6c-2). `kind`는 위의 errno 표(2026-11-11 D70): 없는 명령·`cwd`(디렉터리가 아님도) `'not_found`, 권한 `'permission`, 빈 이름·NUL `'invalid`, 커널이 실행할 수 없는 파일(`ENOEXEC`) 등 `'io`. 인자 순서대로 검사한다: 빈 이름(`empty command name`),
  NUL이 든 인자(`argument contains a NUL byte`), `$PATH`에 없음(`command not found in PATH`; 상대 경로 항목에서만 찾으면 거절,
  `command found only in a relative PATH entry`), 작업 디렉터리(NUL, 없음), 환경 변수 값의 NUL(이름의 NUL은 D132로 E0403), 커널이 실행할 수 없는 파일
  (`not an executable file (run scripts with sh)`: shebang 없는 스크립트를 `/bin/sh`로 몰래 돌리지 않는다).
