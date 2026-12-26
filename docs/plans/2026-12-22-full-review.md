# 언어 명세·바이트코드 VM 점검 결과와 작업 목록 (2026-12-22)

일곱 번째 점검(`2026-11-15-full-review.md`, D162~D173)과 dump 넓히기를 마친 뒤, 언어 명세와 바이트코드 VM 구현을 다시 점검한 결과다.
기준은 CLAUDE.md의 "언어 검토·추천 지침"(아홉 절)이다. 형식은 지난 점검들과 같다. 새 세션이 이 문서만 읽고 항목 하나(또는 한 묶음)를 이어서 고칠 수 있게 썼다.
항목을 처리하면 `처리:` 줄에 커밋과 바꾼 문서를 적는다. 결정 항목 아홉 개는 D174~D182로 정했고(`2026-12-22-full-review-fixes.md`의 표가 기준), **스물두 항목을 2026-12-22에 모두 처리했다**(항목마다 `처리:` 줄; main에 스쿼시 `77fb28e1`, `처리:` 줄의 커밋 번호는 스쿼시 전 작업 브랜치의 것; 미릴리스; 리눅스는 2026-12-26 CI에서 통과(x86·arm·musl)).

## 0. 이 문서를 쓰는 법

- **기준 커밋**: `1794b6eb`(`feat: dump names what the numbers point at, and fung dump proto shows every table`). 줄 번호는 이 커밋 기준이고 함수 이름을 함께 적었다.
- **범위**: 언어 명세(`manual/reference/language/` 15쪽), 앞단(렉서·파서·desugar·resolve·로더·진단), 컴파일러와 바이트코드(수명 분석·검증기), VM 실행 핵심, 값 층과 prelude.
  동시성 런타임의 내부, 표준 모듈, CLI 도구는 범위가 아니다.
- **방법**: 명세 15쪽은 직접 읽고 의심 가는 규칙을 릴리스 바이너리로 돌렸다. 세 영역(앞단, 컴파일러·바이트코드·VM 핵심, 값·prelude)은 따로 점검한 뒤, 주장을 종합 단계에서 다시 돌렸다.
  - 이 문서의 항목은 **모두 종합 단계에서 한 번 더 돌려 같은 결과를 본 것**이다. 예외는 항목에 "다시 돌리지 않음"이나 "재현 안 함(코드 읽기)"이라고 적었다.
  - 모든 실행은 macOS arm64다. 리눅스는 돌리지 않았다. `cargo test`는 돌리지 않았다(저장소를 고치지 않았다).
- **뺀 것**: 지난 점검들의 항목(모두 처리), open-questions "남은 일"·"알려진 한계"·보류 목록. 이전 결정에 닿는 항목은 제목에 그 결정을 적고 새 근거를 적었다(지침 8).
- **재현**: `cargo build --release --locked` 뒤 저장소 루트에서 `F=target/release/fung`. 여러 줄 소스는 `x.fung`로 저장해 `$F run x.fung`. "종료 2"는 컴파일 에러, "종료 1"은 실행 중 에러다.
- **ID**: 지난 점검에 이어 매긴다: SP107~, FE86~, VM60~, VA76~. SP 명세(언어 규칙의 결정) · FE 앞단과 진단 · VM 컴파일러·바이트코드·VM 핵심 · VA 값과 prelude.
- **분류**: 버그(명세가 정답을 말함) · 결정(언어 동작이 바뀜: 선택지 + 추천) · 성능 · 정리 · 문서.
- **심각도**: 높음(정상적인 쓰임에서 프로그램이 죽거나 조용히 틀림) · 중간 · 낮음.
- **고칠 때의 공통 절차**: CLAUDE.md 그대로다(TDD, 커밋 전 검사 전체, CHANGELOG, 매뉴얼 다시 만들기, 기대 출력 bless 뒤 diff 검토).

## 1. 총평

항목은 22개다. **높음은 하나이고, 지난 점검들이 손대지 않은 자리다: 함수를 `for`로 끝내면 조용히 리스트가 쌓인다(SP107).**

- 함수 본문의 끝은 값 자리이고 값 자리의 `for`는 `map`이다. 그래서 `fn worker(jobs): for job in jobs: … ;; ;;`는 일감마다 결과 한 칸을 쥔다. 일감 500만 개에 182 MB(끝에 `nil`을 두면 10 MB), 1억 번째 일감에서 E0806으로 죽는다.
- 같은 자리의 `else` 없는 `if`는 컴파일 에러(E0223)로 드러나는데 `for`는 통과한다.
- 매뉴얼의 일꾼 예제(배우기 12장, 동시성 레퍼런스)가 모두 이 모양이다. 표준 모듈은 `for`를 한 번도 쓰지 않는다.

값이 틀리게 계산되는 코드 생성 버그는 이번에도 없었다(같은 뜻 다른 모양 38,400개와 저장소의 생성기 300,000개, 상수 접기 7,082쌍에서 차이 0). 검증기의 구멍, 내부 에러, 패닉도 없었다.

그 밖은 세 갈래다.

**첫째, 설탕과 풀어 쓴 꼴이 다른 검사를 받는다(지침 2·3).**
- `for k in ks: put(m, k, 1) ;;`는 E0234인데 `each(ks, k => put(m, k, 1))`는 조용히 아무 일도 하지 않는다(SP108). `each`가 이름으로 예외 목록에 들어 있다.
- `x => repeat(x, "3")`은 컴파일 에러인데 `repeat(_, "3")`은 실행해야 걸리고, 리스트가 비면 끝내 걸리지 않는다(SP109).
- 버려지는 `if`의 가지에 쓴 `for`는 `each`인데 `then … else`의 가지에 쓴 `for`는 `map`이다(FE86).

**둘째, 지난 결정이 남긴 성능 절벽 둘.**
- 수명 분석이 "값이 놓이는 것을 볼 수 있는 것은 함수 호출뿐"이라고 본다(11-11 VM19, 11-15 VM58). 문자열의 `+`와 보간도 값을 홀로 쥐었는지 본다. 그래서 `match`로 상태를 풀어 문자열을 쌓는 `fold`가 제곱이다(20만 번에 4.7초, 매개변수 패턴으로 쓰면 0.06초, VM60).
- 함수가 든 두 값의 `==`를 에러로 만든 검사(D116)가 `l == nil`에서도 왼쪽 값 전체를 훑는다. 튜플로 만든 연결 리스트를 `== nil`로 따라가면 제곱이다(4만 개에 3.9초, `match`로 쓰면 4 ms, VA76).

**셋째, 에러가 가리키는 곳.**
- 인자 타입 에러(E0403)가 내장 함수에서는 호출 자리를, 사용자 함수에서는 매개변수 선언을 가리킨다. 꼬리 호출이면 호출한 줄이 에러 어디에도 없다(VM61).
- 태스크 안에서 난 E0809는 상수 이름 대신 "`a global`"이라고 한다(VM62). 모듈 멤버로 부른 E0234는 "`fx.the function`"이라고 한다(FE87).

**단단한 곳**: 앞단은 변형 입력 21,000개와 탐침 약 900개에서 패닉·내부 에러·멈춤이 없었다. 값 층은 내장 함수 × 값 20가지의 4,520개 실행, 같음·순서·해시 40,600개, 표현 문턱(리스트·문자열·맵), 120만 겹 중첩, 찍은 값 되읽기 9,000개에서 아래 항목 말고는 명세대로다. 쥐기만 하는 값의 수명은 3,150개 프로그램에서 모델과 같았고, 꼬리 호출 28가지 모양이 일정한 공간에서 돈다. VM 장의 명령 표와 검증기 설명은 코드와 같다(VM63의 문장 넷만 빼고).

**확인하고 제기하지 않은 것**:
- `fn log(_msg) = nil`처럼 본문이 빈 함수를 문장으로 부르면 E0234다(D141). 개발 중의 빈 함수나 꺼 둔 로거가 걸린다. 규칙대로이고, 통과시키려면 예외가 필요하며, 컴파일 에러가 `_ = …`를 알려 준다.
- `starts_with(f, prefix)`의 `prefix`가 빈 문자열이면 E0403이다(D118). 설정이 비었을 때에만 나지만 처음 돌릴 때 드러나고, 새 근거가 없다.
- 쓰지 않는 `type` 별칭은 E0239가 아니다(D101에서 그대로 두기로 함).
- 컴파일 때 메모리가 문장 하나에 약 3 KB다(10만 줄짜리 리터럴 표에 1 GB, 영역 점검의 측정). 생성한 데이터 파일에서만 보인다.

## 2. 추천 작업 순서

1. **높음**: SP107(결정). 어느 쪽을 고르든 매뉴얼의 일꾼 예제 아홉 곳은 고친다.
2. **결정 없이 고칠 버그**: SP109 · VM61 · VA77 · FE87 · VM62 · FE86(SP107의 결정에 달렸다).
3. **성능**: VM60 → VA76 → FE88.
4. **결정**: SP108 → SP110 → SP111 → SP112 → VA79 → VA80 → VA78.
5. **정리와 문서**: FE89 · VA81 · VM64 · SP113 · VM63.

## 3. 목록

| ID | 제목 | 분류 | 심각도 |
|---|---|---|---|
| SP107 | 함수 끝의 `for`는 조용히 리스트를 쌓고, 오래 도는 작업자는 그 때문에 죽는다 | 결정 | 높음 |
| SP108 | `each`에 넘긴 함수가 아무 일도 하지 않아도 문장이 통과한다 | 결정 | 중간 |
| SP109 | 부분 적용에 쓴 리터럴 인자는 컴파일 때 검사하지 않는다 | 버그 | 중간 |
| SP110 | 직접 쓴 리터럴의 검사가 닿지 않는 두 자리 | 결정 | 낮음 |
| SP111 | 모든 가지가 `return`인 `match`를 대입의 오른쪽에 쓰면 뒤 문장이 E0131이 아니다 | 결정 | 낮음 |
| SP112 | 함수가 묶인 이름의 호출 검사가 튜플·리스트 패턴만 따라간다 | 결정 | 낮음 |
| SP113 | 명세에 남은 낡은 문장 둘 | 문서 | 낮음 |
| FE86 | 버려지는 `then … else`의 가지에 쓴 `for`가 `map`으로 돈다 | 버그 | 낮음 |
| FE87 | 모듈 멤버로 부른 호출의 E0234가 소스에 없는 이름을 보인다 | 버그 | 낮음 |
| FE88 | `match` 절의 덮임 검사가 구조 패턴에서는 여전히 절 수의 제곱이다 | 성능 | 낮음 |
| FE89 | 진단의 작은 것들 | 정리 | 낮음 |
| VM60 | 함수를 부르지 않고 끝나는 가지가 죽은 값을 쥐어 `+`와 보간이 매번 복사한다 | 성능 | 중간 |
| VM61 | 인자 타입 에러(E0403)가 사용자 함수에서는 호출 자리가 아니라 매개변수를 가리킨다 | 버그 | 중간 |
| VM62 | 태스크 안에서 난 E0809가 상수 이름 대신 "`a global`"이라고 한다 | 버그 | 낮음 |
| VM63 | 바이트코드를 설명하는 낡은 문장들 | 문서 | 낮음 |
| VM64 | 실행 루프에 남은, 닿을 수 없는 뒤로 점프 길 | 정리 | 낮음 |
| VA76 | `==`가 `nil`과 견줄 때도 왼쪽 값 전체를 걷는다 | 성능 | 중간 |
| VA77 | `sym(s)`가 렉서가 거절하는 이름을 받는다 | 버그 | 낮음 |
| VA78 | 가장 작은 기간은 값으로는 있는데 쓸 수도 되읽을 수도 없다 | 결정 | 낮음 |
| VA79 | 리스트 인자의 틀린 원소가 함수에 따라 E0403이고 E0506이다 | 결정 | 낮음 |
| VA80 | 컬렉션을 받는 함수 가운데 `from_bytes`만 범위를 받지 않는다 | 결정 | 낮음 |
| VA81 | `"" in s`의 에러가 연산자에 없는 인자 이름 `x`를 말한다 | 정리 | 낮음 |

## 4. 명세 (SP)

### SP107. 함수 끝의 `for`는 조용히 리스트를 쌓고, 오래 도는 작업자는 그 때문에 죽는다 — 결정, 높음 (D143에 닿음)

쉬운 말로: 채널에서 일감을 받아 처리하는 함수를 `for`로 끝내면, 쓰지도 않을 결과 리스트가 일감마다 한 칸씩 자란다. 1억 번째 일감에서 프로그램이 죽는다. 끝에 `nil` 한 줄을 더 쓰면 괜찮다.

- 재현 1 (되는 모양과 죽는 모양). 두 함수의 차이는 끝의 `nil` 한 줄이다.
```
fn worker(jobs):          # 죽는다: 함수의 끝은 값 자리라 이 for는 map이다
  for job in jobs:
    handle(job)
  ;;
;;

fn worker(jobs):          # 된다: for가 문장이라 each다
  for job in jobs:
    handle(job)
  ;;
  nil
;;
```
  받는 끝에 일감 100,000,100개를 보내면 첫 모양은 1억 번째에서 멈춘다(종료 1, 약 32초, 그때까지 최대 1.6 GB):
```
error[E0806]: too many elements (limit 100000000)
4 |   for job in jobs:
```
- 재현 2 (메모리). 범위 5,000,000번에 첫 모양 182 MB, 둘째 모양 10 MB(`/usr/bin/time -l`의 최대 상주 크기). 채널 작업자 2,000,000개에 81 MB와 10 MB. 일감 하나에 약 35바이트다.
- 같은 자리의 다른 것은 컴파일 에러로 드러난다: 함수 끝의 `else` 없는 `if`는 E0223, 빈 `match` 절과 대입으로 끝나는 블록은 E0224다. `for`만 통과하고, 에러 대신 리스트를 만든다.
- 람다도 같다: `spawn(s, () => for j in jobs: run(j) ;;)`의 `for`는 람다의 값이라 `map`이다.
- **매뉴얼이 가르치는 모양이 바로 이것이다.** 배우기 12장의 일꾼(`manual/learn/12-concurrency.md` 223행 `fn worker(id, jobs, results): for job in jobs: … ;; ;;`), 동시성 레퍼런스의 `spawn(s, fn(): for j in jobs: … ;; ;;)`(`manual/reference/prelude/concurrency.md` 542·620행)이 모두 `for`로 끝난다. 표준 모듈(`extras/*.fung`)은 `for`를 한 번도 쓰지 않고 `each`만 쓴다.
- 명세 근거: 구현은 명세대로다. `conditions.md` "함수 본문의 마지막 항목도 값을 쓰는 자리다", `for.md` "값을 쓰는 자리의 `for`는 `map`처럼 결과로 리스트를 돌려준다". 문제는 두 규칙이 만나는 자리다: 같은 `for`가 **뒤에 한 줄이 있느냐에 따라** 리스트를 만들기도 하고 아니기도 하는데(지침 2 "같은 것이 자리에 따라 다르게 동작"), 그 차이가 에러가 아니라 메모리로만 보인다(지침 5 "조용한 실패").
- 이전 기록: D143(2026-11-14, 사용자 확정)이 "`for`는 `map`·`each`의 편의용 설탕"으로 정했다. 그때 본 것은 본문의 `return`·`?`였고, 함수 끝의 `for`가 쌓는 리스트와 그 한도는 보지 않았다. open-questions "알려진 한계"에도 없다.
- 원인 위치: `crates/fung-front/src/desugar.rs` `for`를 푸는 곳(약 516행, `if discard { "each" } else { "map" }`). 함수 본문의 끝은 `discard`가 아니다.
- 선택지:
  - (가) 그대로 둔다. `for.md`·`conditions.md`·배우기 4장·12장에 "함수를 `for`로 끝내면 리스트를 돌려준다, 돌기만 하려면 `nil`로 맺는다"를 적고 매뉴얼의 예제 아홉 곳을 고친다.
  - (나) 추천. **`for`는 문장이다(`each`의 설탕 하나).** 리스트는 `map`으로 만든다. 값 자리에 쓴 `for`는 대입으로 끝나는 블록처럼 E0224다. 그래서 `for`로 끝나는 함수는 지금의 `if`처럼 컴파일 에러로 드러나고 `nil`로 맺는다.
  - (다) `for`는 `each` 호출처럼 `nil`을 내는 식이다. (나)와 같되 `for`로 끝나는 함수는 `nil`을 돌려주고 끝의 `nil`이 필요 없다. 대신 `rs = for f in files: fs.remove(f) ;;`가 조용히 `nil`을 묶는다.
- 지침: 2(자리에 따라 달라지는 `for`)와 3(`map`과 같은 일을 하는 둘째 방법)이 (나)·(다)를 가리킨다. 5(조용한 실패)는 (나)를 (다)보다 앞에 둔다. 지침 3의 "문법 설탕은 일부러 둔 것"(D143)은 (가)를 가리킨다. 이 항목은 D143의 반쪽(`for`가 `map`이기도 하다)을 뒤집자는 제안이다.
- (나)가 깎는 편의와 그 실제 비용:
```
kept = for c in chars(name): c in ok then c else "-" ;;      # 지금
kept = map(chars(name), c => c in ok then c else "-")        # (나)

pairs_out = for (k, v) in pairs(m): "${k}=${v}" ;;           # 지금
pairs_out = map(pairs(m), ((k, v)) => "${k}=${v}")           # (나): 괄호 한 겹 더
```
  값 자리의 `for`는 저장소의 `.fung` 파일(`examples`·`extras`·`bench`·`tests/lang`)에 11곳이다(`examples`에는 한 곳). 문장 `for`는 그대로다. `for`로 끝나던 함수는 끝에 `nil` 한 줄이 든다(컴파일 에러가 알려 준다). 함께 사라지는 규칙: "값 자리의 `for`는 E0234 판정에서도 `map`"(D160), `test` 블록 끝의 `for`(D90의 한 줄), `for.md`의 "값을 쓰는 자리/버리는 자리" 구분.
- (가)가 남기는 것과 그 실제 비용: 가장 자연스러운 작업자 모양이 일감마다 35바이트를 쥐고 1억 번째에 죽는다. 초당 1,000건이면 하루 3 GB, 28시간 뒤 E0806이다. 짧은 스크립트에서는 보이지 않는다(낭비뿐). SRE가 쓰는 오래 도는 도구에서만, 한참 뒤에 드러난다.
- 확신: 문제는 확실하다. 선택은 중간이다. (나)와 (다) 사이는 낮다((다)는 끝의 `nil`이 필요 없어 편하지만 조용한 `nil`이 하나 남는다).
- 결정: D174 (2026-12-22, 사용자 확정) (나). `for`는 문장이고 값이 없다. `if`는 그대로다. 까닭과 할 일은 `docs/plans/2026-12-22-full-review-fixes.md`. 아직 고치지 않았다.
- 처리: 결정 D174. 2026-12-22, `1283eb22`. 파서가 식 자리의 `for`를 E0110으로 거절하고(도움말 "`for` is a statement and has no value: write it on a line of its own, and build a list with `map`"), 값으로 쓰는 블록이 `for`로 끝나면 E0224다("… ends with a `for`, so the value is nil"). desugar는 `for`를 `each` 하나로 푼다. 저장소의 `.fung`(`extras`·`examples`·`tests/lang`·`bench`·시험 자료)과 매뉴얼 예제를 고쳤다: `for`로 끝나는 함수에 `nil`, 값 자리의 `for`는 `map`. 문서 `for.md`·`grammar.md`·`blocks.md`·`errors.md`·배우기 4·9·12장·`vm/05-desugar.md`, 설계 01. 번호(E0110·E0224)는 고치며 고른 것이라 결정 문서 3절에 적었다. 브랜치 검토에서: E0206의 `for` 도움말이 이제 에러인 `xs = for … ;;`를 권하던 것을 고쳤다("… and a `for` has no value: make the values with `map`, or one value with `fold` or `find`").

### SP108. `each`에 넘긴 함수가 아무 일도 하지 않아도 문장이 통과한다 — 결정, 중간 (D90·D141에 닿음)

쉬운 말로: `put`이 맵을 고친다고 착각한 순회가 `for`로 쓰면 컴파일 에러인데 `each`로 쓰면 조용히 아무 일도 하지 않는다.

- 재현 (종료 0, `{}`를 찍는다):
```
users = [{name: "a"}, {name: "b"}]
seen = {}
each(users, u => put(seen, u.name, true))
print(seen)
```
  같은 순회를 `for u in users: put(seen, u.name, true) ;;`로 쓰면 종료 2:
```
error[E0234]: the result of `put(…)` is computed and discarded
```
  `each(lines, upper)`, `lines |> each(trim)`, `each(rx, x => x * 2)`도 통과한다. `map(xs, x => x * 2)` 문장은 E0234다.
- 같은 목록의 나머지도 통과한다(종료 0): `scope(_s => 1 + 1)`, `timeout(() => 1 + 1, 1s)`, `with(() => 1, x => x + 1, _x => nil)`을 문장으로.
- 명세 근거: `blocks.md` "함수를 받는 함수는 받은 함수가 효과 없을 때만 효과가 없다", "받는 끝에서 꺼내는 일이 효과로 세어지는 것은 `recv`·`recv_now`와 **본문에 효과가 있는** `for`·`each`다". 본문에 효과가 없는 `each`는 효과가 없다고 읽힌다. `for.md` "`for`는 `map`·`each`의 설탕이고 `for`로만 할 수 있는 일은 없다": 지금은 설탕이 받는 검사를 풀어 쓴 꼴이 받지 않는다.
- 원인 위치: `crates/fung-vm/src/vm/atom.rs` `CALLS_OR_RAISES`(약 352행)가 `fail`·`each`·`scope`·`timeout`·`with`·`supervise`를 이름으로 빼 둔다(지침 2 "특정 이름을 나열하는 규칙"). `resolve/effect.rs`는 `f`·`pred`라는 이름의 매개변수만 "받아서 부르는 함수"로 본다(약 379행).
- 선택지:
  - (가) 추천. `each`·`scope`·`timeout`·`with`·`supervise`도 `map`과 같은 규칙이다: 넘긴 함수가 모두 효과 없으면 그 호출도 효과 없고, 문장이면 E0234다. 목록에는 `fail`만 남는다(프로그램을 멈추는 것은 명세가 이미 효과로 센다).
  - (나) `each`만 (가)로.
  - (다) 그대로 두고 `blocks.md`의 두 문장을 고친다.
- (가)의 실제 비용: 받는 끝을 비우기만 하는 `each(rx, _x => nil)`은 `_ = each(rx, _x => nil)`로 쓴다(`_ = take(rx, 2)`와 같은 꼴, D159). E0234의 문구 "the result of `each(…)` is computed and discarded"는 `each`의 값이 `nil`이라 어색하므로 문구를 함께 본다. 저장소의 `.fung` 가운데 새로 걸리는 것은 세지 않았다.
- (다)의 실제 비용: 불변 컬렉션에서 가장 흔한 실수(D141이 `put` 문장을 잡는 까닭)가 `each` 안에서만 조용하다.
- 확신: 동작은 확실하다. (가)와 (나) 사이는 중간이다(`scope`·`timeout`의 실수는 `each`보다 드물다).
- (가)의 시험판 (2026-12-22, 사용자 요청; 커밋하지 않고 되돌림, macOS만). `CALLS_OR_RAISES`에 `fail`만 남기고 명세 표를 다시 만들어 전체에 돌렸다.
  - 명세 표: 다섯 줄(`each`·`scope`·`supervise`·`timeout`·`with`)에 `pure`가 붙고, fung으로 쓴 다른 함수의 표시는 하나도 바뀌지 않는다. `pure` 표시는 E0234에만 쓰인다(swap의 E0707은 `EFFECTS` 표).
  - **부르는 매개변수의 규칙을 함께 바꿔야 한다.** `effect::spec_calls`는 이름이 `f`·`pred`인 매개변수만 "받아서 부르는 함수"로 본다. `with(acquire, use, release)`·`supervise(f, on_fail)`은 이름이 달라서, 이름 규칙 그대로면 효과가 있는 `with(() => fs.open(…)!, f => fs.write_line(f, "x"), f => close(f))` 문장이 E0234로 막힌다(돌려 확인). "타입이 `fn`인 매개변수"로 바꾸면 통과한다(지금의 `f`·`pred`는 모두 `fn` 타입이라 다른 함수의 판정은 같다).
  - 저장소: `.fung` 521개 가운데 새로 걸리는 것은 둘(`tests/lang/discard.fung`·`err_discard_list_each.fung`, 둘 다 효과 없는 함수로 E0606을 시험하던 것). Rust 안의 시험 프로그램 넷(`perf`의 재기 반복, `signals`의 `each(0..20, _ => sort(xs))`, `deadline_tests`의 `timeout(() => 1, 10s)`, `atom_tests`의 `for y in ch: _ = y ;;`). 매뉴얼 예제 여덟(아래). `bench/`는 없음.
  - 되는 코드 22가지(효과 있는 `each`·`scope`·`timeout`·`with`·`supervise`, 넘겨받은 함수·모르는 함수·다른 파일의 함수, `!`·`fail`·`assert`가 든 본문, `swap`, 부분 적용 `send(tx, _)`, 파이프)는 모두 그대로 통과한다.
  - 새로 잡히는 실수 가운데 눈에 띄는 것: 단언이 없는 시험 `test "upper": each(cases, c => upper(c.in) == c.want) ;;`(지금은 틀린 사례가 있어도 `1 passed`), `each(["1", "x"], parse_int)`(지금은 값에 따라 종료 0이거나 실행 중 E0606: 지침 4), `timeout(() => slow(n), 50ms)` 문장(지금은 시간이 넘을 때만 E0606), 다른 파일의 효과 없는 함수(`each(xs, util.shout)`)와 사용자 함수를 거친 것(`for_all(xs, upper)`).
  - **`for`에도 닿는다(점검 때 보지 못한 비용).** 본문에 효과가 없지만 버리는 식도 없는 `for`는 지금 통과하고 (가)에서 E0234다: 닫히기를 기다리는 `for _ in stop: ;;`(`manual/reference/prelude/concurrency.md`의 예제), 비우는 `for _ in rx: ;;`, 재기용 `for i in 0..n: _ = work(i) ;;`. D174로 `for`는 `_ =`를 받을 수 없으므로 이 셋은 `for`로 쓸 길이 없고 `wait_closed(stop)`, `_ = each(rx, _x => nil)`, `_ = each(0..n, i => work(i))`로 쓴다(셋 다 지금 동작함을 확인).
  - 초보자의 다시 묶기(`for f in files: count = count + 1 ;;`)는 E0238 앞에 E0234가 하나 더 나온다(매뉴얼의 에러 예제 여섯: E0238 다섯, E0237 하나). 인자가 틀린 호출처럼("그 에러이지 E0234가 아니다", `note_call`의 `wrong`) 본문에 다른 에러가 있으면 E0234를 내지 않아야 한다.
  - 도움말이 맞지 않는다: "`each` computes a value with its function; … run the function for its effects with `each` or a `for` statement". `each`·`for`와 네 함수의 문구를 새로 써야 한다.
  - 닿지 않는 곳(한계): 문장만 본다. `x = each(xs, trim)`(값 `nil`), `scope(fn(_s): each(xs, trim) ;;)!`(범위 함수의 끝은 값 자리, `!`는 효과), `timeout(() => 1 + 1, 1s)!`는 그대로 통과한다.
  - (가)와 (나)의 실제 차이: `scope`·`timeout`·`with`·`supervise`는 `Ok`/`Err`를 돌려주므로 제대로 쓴 문장에는 `!`·`?`가 붙고, 그러면 어느 쪽에서도 걸리지 않는다. (가)가 더 잡는 것은 `!`·`?` 없이 결과를 버린 문장뿐이고, 그것은 지금도 실패할 때 E0606이다. 차이는 그 에러가 컴파일 때로 오는 것과 예외 목록에서 이름 넷이 빠지는 것이다.
- 결정: D175 (2026-12-22, 사용자 확정) (가). 함께 정한 것 셋(효과 없는 `for`도 E0234, 부르는 매개변수는 타입이 `fn`인 것, 본문에 다른 에러가 있으면 E0234를 내지 않음)과 할 일은 `docs/plans/2026-12-22-full-review-fixes.md`. 아직 고치지 않았다.
- 처리: 결정 D175. 2026-12-22, `1283eb22`. `vm/atom.rs`의 `CALLS_OR_RAISES`에 `fail`만 남기고 `each`·`scope`·`timeout`·`with`·`supervise`를 뺐다. `effect.rs` `spec_calls`는 타입이 `fn`인 매개변수를 부르는 것으로 본다(`spec/builtins.txt`의 타입). 효과 없는 `for`도 E0234다. 문구: `for`는 "what this `for` computes is computed and discarded", 호출은 "the function given to `each` has no effect, so this call has none: …". 문서 `collections.md`·`concurrency.md`·`errors.md`, 설계 01.

### SP109. 부분 적용에 쓴 리터럴 인자는 컴파일 때 검사하지 않는다 — 버그, 중간

쉬운 말로: `x => repeat(x, "3")`은 컴파일 에러인데 같은 뜻의 `repeat(_, "3")`은 실행해야 걸리고, 리스트가 비어 있으면 끝내 걸리지 않는다.

- 재현 (종료 0, `ran`과 `[]`):
```
print("ran")
names = []
padded = map(names, repeat(_, "3"))
print(padded)
```
  람다로 쓰면 종료 2: `error[E0403]: argument n must be int, got str`.
- 사용자 함수도 같다: `fn add(a: int, b: int) = a + b` 뒤의 `inc = add("1", _)`는 통과하고, `inc(2)`를 부를 때 E0403이다(부르지 않으면 끝내 없다). 표준 모듈도 같다: `map(urls, http.get(_, timeout: 5))`는 `urls`가 비면 종료 0.
- 부분 적용의 인자 **개수와 이름**은 만드는 자리에서 컴파일 때 본다(`add(1, 2, _)`는 E0402, `add(_, c: 1)`은 E0406). 타입만 빠졌다.
- 명세 근거: `types.md` "대상이 정해진 호출의 리터럴 인자. 그 자리에 직접 쓴 리터럴만 본다", `functions.md` "`f(a, _)`는 `x => f(a, x)`이고". 리터럴은 그 자리에 직접 쓰여 있다.
- 원인 위치: `desugar.rs` `partial_with`(약 445~461행)가 고정 인자를 숨은 이름(`$p1`)에 묶고, `resolve/call.rs` `call`(약 380행)의 `annot::argument_error`는 이름을 따라가지 않는다(D164).
- 고치는 법: 숨은 이름 `$p…`는 사용자의 이름이 아니므로, 검사가 그 이름이 묶인 식을 보게 한다(D164는 그대로다). 또는 풀기 전에 검사한다.
- 처리: 2026-12-22, `53a6e766`(D176과 함께). 부분 적용이 쥔 리터럴 인자(`Resolver.kept`)도 `annot::argument_error`가 본다: `f(_, "a")`가 그 자리에서 E0403. 시험 `resolve/tests.rs`.

### SP110. 직접 쓴 리터럴의 검사가 닿지 않는 두 자리 — 결정, 낮음 (D166에 닿음)

쉬운 말로: "리터럴이 타입을 틀리면 컴파일 때 잡는다"는 규칙이 `??`의 오른쪽에 쓴 반환값과 문자열 보간 속에는 닿지 않는다.

- 재현 1 (종료 1; "환경 변수가 없을 때에만 난다"고 적었던 것은 틀렸다, 아래 시험판의 바로잡음):
```
fn port() -> int = env("PORT_NOT_SET") ?? "8080"
print("ran")
print(port())
```
```
ran
error[E0404]: return value must be int, got str
```
  `then … else`의 가지(`c then 1 else "x"`), `return "x"`, `a ?? return "x"`는 컴파일 때 E0404다. `??`의 오른쪽 값만 빠졌다.
- 재현 2 (종료 1): `print("ran")` 뒤의 `x = "v: ${nil}"`는 `ran`을 찍고 E0519다. `"${Err("x")}"`, `"${x => x}"`도 같다.
- 명세 근거: `types.md`는 돌려주는 리터럴의 자리를 "본문의 끝, 그 끝의 `if`·`match`·`then … else`의 가지 끝, `return`의 값"으로 적는다(`??`가 없다). `functions.md`는 `??`·`and`·`or`의 오른쪽을 "가지"라고 부르고 꼬리 호출과 `return`의 자리를 "같은 목록"이라고 한다(D167). `conditions.md`는 리터럴 규칙을 "연산을 가리지 않는 한 규칙"이라고 적고 보간을 들지 않는다.
- 원인 위치: `resolve/annot.rs`의 돌려주는 리터럴 모으기(약 89~102행), `resolve/value.rs` `literal_type_error`(`Interp` 경우가 없다).
- 선택지:
  - (가) 추천. 둘 다 넣는다: 돌려주는 리터럴의 자리는 "가지" 목록 그대로(`??`의 오른쪽 포함), 보간 속 리터럴은 E0519.
  - (나) 재현 1만 넣는다.
  - (다) 그대로.
- 실제 비용: 재현 1은 쓸 만한 코드다(기본값을 문자열로 쓰고 `-> int`를 붙임). 기본값이 쓰이는 길에서만 나므로 그 환경에서 처음 돌릴 때 드러난다(조용하지는 않다). 재현 2는 실제로 쓸 코드가 아니다: 규칙을 "한 규칙"으로 지키는 값뿐이다.
- (가)의 시험판 (2026-12-22, 사용자 요청; 커밋하지 않고 되돌림, macOS만). 세 단계로 만들어 각각 전체에 돌렸다.
  - **재현 1의 예가 틀렸다(바로잡음).** `env`는 문자열을 돌려주므로 `fn port() -> int = env("PORT") ?? "8080"`은 변수가 있어도 E0404다(두 길 모두 에러라 처음 돌리면 드러난다). 한 길에서만 나는 실제 모양은 왼쪽이 맞는 타입이고 기본값만 틀린 것이다: `fn limit(m) -> int = get(m, "limit") ?? "10"`은 키가 있으면 통과하고 없을 때만 E0404다.
  - **시험판 1, (가) 그대로** (`annot.rs`의 `ends`에 `??`의 오른쪽과 `and`·`or`의 오른쪽 불 리터럴, `literal_type_error`에 보간의 조각; 33줄). `.fung` 521개 가운데 달라지는 것은 하나(`tests/lang/err_interp_nil.fung`: 리터럴 `nil`로 실행 중의 E0519를 시험하던 것, 종료 1 → 2). 전체 시험은 1658 통과, 4 실패(모두 그 파일의 기대 출력: dump·run·check·test). 매뉴얼은 그대로다(바뀌는 예제 없음).
  - 새로 컴파일 때 잡히는 것: `-> int`의 `get(m, "n") ?? "10"`, 블록 끝의 `p ?? "8080"`, `a ?? b ?? "none"`, `a ?? (c then 1 else "x")`, `return x ?? "zero"`, `match` 절 끝의 `a ?? "x"`, 익명 `fn`의 끝, 별칭·태그 유니온 반환 타입(`-> Red | Green`의 `?? Blue`), `-> dur`의 `?? 30`, `-> int`의 `a > 0 and true`. 보간은 `"${nil}"`·`"${Ok(1)}"`·`"${Err("e")}"`·`"${x => x}"`·`"${fn(a): a ;;}"`·`"${print(_, 1)}"`·안쪽 보간. 에러의 자리는 그 리터럴이다(실행 중에는 함수 머리나 문자열의 처음을 가리킨다).
  - 그대로인 것(되는 코드 19가지): 맞는 기본값(`?? 10`, `?? 1.5`와 `num`, `?? 'fast`와 `sym`, `?? []`와 `list`, `?? 30s`와 `dur`), 유니온·`any`·표기 없는 반환, `?? return 80`, `parse_int(env("PORT") ?? "8080")!`, 이름에 묶은 뒤 쓰기, 람다(표기 없음), 보간 속의 수·불·리스트·맵·튜플·범위·심볼·태그·기간·문자열, `str(nil)`, `n ?? "none"`.
  - 닿지 않는 곳(한계): 리스트·맵·태그 리터럴 안의 `nil`·결과(`"${[1, nil]}"`, `"${Red(nil)}"`, `"${{a: Ok(1)}}"`)는 실행할 때다("원소가 정하는 것은 실행할 때", 지금 규칙 그대로). 이름은 따라가지 않는다(D164): `name = env("X")` 뒤의 `"${name}"`.
  - 고칠 때 볼 것: `fn f() -> int = 1 ?? "x"`는 E0243(오른쪽은 결코 쓰이지 않음)과 E0404가 함께 나온다. 왼쪽이 E0243이면 오른쪽을 보지 않는다.
  - **실제 코드에는 자리 1의 모양이 거의 없다.** 반환 타입을 적은 함수는 `extras`·`examples`·`bench`에 0개(전체 270개 가운데)이고 `tests/lang`에 18개다. `?? 리터럴`은 `.fung`에 24곳, 매뉴얼에 63곳인데 반환 타입이 있는 함수의 끝에 온 것은 하나도 없다.
  - **같은 실수가 인자 자리에서는 (가)로도 잡히지 않는다(점검 때 보지 못한 것).** 내장 함수는 모두 매개변수 타입이 있어서(D173) 이 모양이 더 흔하다: `sleep(get(cfg, "wait") ?? 5)`(E0403 `d` must be dur), `take(xs, get(cfg, "n") ?? "2")`, `timeout(f, get(cfg, "t") ?? 30)`, `join(xs, get(cfg, "sep") ?? 1)`, `listen(c then 1 else "x")`, 이름 인자도. 모두 기본값이 쓰이는 길에서만 실행 중에 난다. 지금 규칙은 돌려주는 자리만 가지를 따라가고(`c then 80 else "8080"`은 E0404) 인자·기본값·연산자의 자리는 따라가지 않는다(`f(c then 1 else "x")`는 실행할 때 E0403): "같은 것이 자리에 따라 다르게"다.
  - **시험판 2, 인자와 기본값도 가지를 따라감**(`argument`가 `ends`를 씀, 6줄 더). 위의 여덟 모양이 모두 컴파일 때 E0403이고 맞는 코드 넷은 그대로다. `.fung` 521개와 전체 시험은 시험판 1과 같다(새로 걸리는 것 없음, 1658 통과, 같은 4 실패).
  - **시험판 3, 연산자의 피연산자도**(한 번에 피연산자 하나를 그 가지 끝의 리터럴로 바꿔 같은 검사를 돌림; 조건과 `??`의 왼쪽은 넣지 않은 거친 판). `(get(m, "count") ?? "0") + 1`(E0501), `not (c then 1 else 2)`, `-(x ?? "x")`, `(c then Ok(1) else 2)!`, `(x ?? 1)(2)`, `(x ?? 1).name`, `"n=${x ?? nil}"`, `1 + (if c: 2 else: "x" ;;)`가 컴파일 때 잡힌다. 두 피연산자가 모두 가지인 것(`(c then 1 else "a") + (c then 2 else "b")`, 같은 조건이라 맞는 프로그램)은 걸리지 않는다: 다른 쪽의 타입이 문법으로 드러날 때만 본다. `(c then 1 else nil) ?? 0`도 그대로다. `.fung` 521개와 매뉴얼의 예제는 시험판 1과 같다(새로 걸리는 것 없음). 전체 시험은 1657 통과, 5 실패: 같은 넷과, 빌드 폴더를 저장소 밖에 두어서 난 `walker_matches_the_expected_listings`(시험판과 무관).
  - 닿는 범위의 어림: `?? 리터럴`이 호출의 괄호 안에 있는 것은 `.fung` 8곳·매뉴얼 13곳(전체의 약 4분의 1), 나머지는 이름에 묶은 뒤 쓴다(`port = env("PORT") ?? "8080"`). 이름은 따라가지 않으므로(D164) 어느 시험판도 그 모양에는 닿지 않는다.
  - (라) (시험판 뒤에 낸 선택지): 리터럴 검사가 모든 자리에서 가지 끝까지 본다(시험판 1~3을 합친 것). "가지의 끝에 쓴 리터럴은 그 식이 놓인 자리에 쓴 리터럴이다."
- 결정: D176 (2026-12-22, 사용자 확정) (라). 추천이 (가)에서 (라)로 바뀌었다. 함께 정한 것(보간은 조각 자신의 타입만, E0243이면 오른쪽을 보지 않음, 두 값의 검사는 다른 쪽이 직접 쓴 리터럴일 때만)과 고칠 때 정할 것, 할 일은 `docs/plans/2026-12-22-full-review-fixes.md`. 아직 고치지 않았다.
- 처리: 결정 D176. 2026-12-22, `53a6e766`. `annot::ends`가 가지 끝(`if`·`match` 절의 본문 끝, `then … else`의 두 쪽, `??`·`and`·`or`의 오른쪽)의 리터럴을 모으고, 돌려주는 값·인자·기본값·피연산자·보간의 조각이 모두 그것을 본다. 보간의 `nil`·`Ok`·`Err`·함수 리터럴은 컴파일 때 E0519. `??`의 왼쪽(E0243)은 모든 가지 끝이 `nil`이 아닌 리터럴일 때, 조건 자리와 `and`·`or`의 왼쪽도 본다(저장소에 새로 걸린 것은 없었다). 문서 `conditions.md`·`results.md`·`types.md`·`errors.md`·`vm/06-resolve.md`, 골든 `branch_end_literals`와 `err_branch_end_*` 여섯, 설계 07. 브랜치 검토에서: `??`의 오른쪽은 왼쪽이 `nil`이나 `Err`일 수 있을 때만 가지다. 왼쪽의 모든 끝이 그 둘이 아닌 리터럴이면(`annot.rs` `passes`) 오른쪽의 리터럴을 보지 않는다: `fi((c then 1 else 2) ?? "x")`가 E0243과 E0403 둘이던 것이 E0243 하나가 되고, `fi(Ok(1) ?? "x")`는 에러가 아니다. 시험 `the_right_of_a_coalesce_nothing_reaches_is_not_checked`, `perf.rs` `a_long_coalesce_chain_compiles_in_linear_time`(`??` 6,000개).

### SP111. 모든 가지가 `return`인 `match`를 대입의 오른쪽에 쓰면 뒤 문장이 E0131이 아니다 — 결정, 낮음 (D111에 닿음)

쉬운 말로: 결코 실행되지 않는 문장을 잡는 검사가, 그 앞 문장이 `x = match …` 모양이면 놓친다.

- 재현 (종료 0, `one`을 찍는다. 마지막 `x`는 결코 실행되지 않고 `x`는 묶이지 않는다):
```
fn f(c):
  x = match c:
    1 => return "one"
    _ => return "other"
  ;;
  x
;;
print(f(1))
```
  문장으로 쓴 `match c: 1 => return 1; _ => return 2 ;;` 뒤의 문장은 E0131이다. `x = if c: return 1 else: return 2 ;;`, `_ = c then return 1 else return 2`도 통과한다.
- 명세 근거: 구현은 `functions.md`의 글자대로다("끝까지 갈 수 없는 **문장**은 `return`, 그리고 모든 가지가 그런 문장으로 끝나는 `if`·`match`·`then … else`"). 지침 2의 "규칙의 까닭은 닿는데 가장 단순한 모양에서만 적용되는 것"이다.
- 원인 위치: `parser/stmt.rs` `never_completes`(약 383~402행)가 문장의 머리만 본다.
- 선택지:
  - (가) 추천(약하게). 끝까지 갈 수 없는 식을 늘 평가하는 식(대입의 오른쪽, 인자, 피연산자)도 끝까지 갈 수 없다. 규칙에서 "문장"이라는 단서가 빠진다.
  - (나) 그대로.
- 실제 비용: (나)가 놓치는 것은 고치다 남은 죽은 코드다. 틀린 값은 나오지 않고 드물다.
- 결정을 물으며 다시 돌려 본 것 (2026-12-22, macOS만):
  - **빈틈은 E0131이 아니라 E0132에 있다.** `x = return 1`, `return return c`, `a ?? (return c)`, `(return c)`는 모두 E0132(`return`은 문장이거나 가지의 끝)다. 그런데 같은 자리에 "돌아가는 일밖에 하지 않는 식"을 쓰면 통과한다: `x = c then return 1 else return 2`, `len(c then return 1 else return 2)`(`len`은 결코 불리지 않는다), `1 + (…)`, `[…]`, `"v=${…}"`, `return c then return 1 else return 2`, `if c then return 1 else return 2:`, `for v in (…):`, `(…) ?? 3`. `return`을 가지 하나로 감싸면 E0132가 닿지 않는다.
  - `x = (모든 가지가 return인 식)`은 죽은 코드 없이는 컴파일되지 않는다: 뒤에 `x`를 읽는 문장이 없으면 E0239(쓰지 않는 이름)나 E0224이고, 있으면 그 문장이 죽은 코드다. 곧 이 모양은 언제나 틀린 프로그램이다.
  - (가)는 뒤 문장이 있을 때만 잡는다: `fn f(c) = len(c then return 1 else return 2)`는 (가)에서도 통과한다.
  - (다) (새 선택지): `return`이 E0132인 자리에서는 끝까지 갈 수 없는 식도 E0132다. 규칙은 "끝까지 갈 수 없는 식(`return`, 모든 가지가 그렇게 끝나는 `if`·`match`·`then … else`)은 문장이거나 가지의 끝이다"가 되고, E0131의 문장("끝까지 갈 수 없는 **문장** 뒤의 문장")은 고치지 않아도 빈틈이 없어진다(그런 식은 문장으로만 설 수 있으므로).
  - (다)의 시험판(파서 뒤에 한 번 훑는 26줄; 커밋하지 않고 되돌림): 위의 모양 열넷이 모두 E0132, 한 가지만 돌아가는 것(`x = match c: 1 => "one"; _ => return "other" ;;`, `x = c and return 1`, `fn f(c) = c then return 1 else return 2`)은 그대로다. `.fung` 521개 가운데 달라지는 것 0개, 전체 시험 1662 통과 0 실패(매뉴얼 포함).
  - (다)가 막는 맞는 프로그램 하나: `x = a ?? (c then return 1 else return 2)`(괄호 바로 안은 지금도 `return`의 자리가 아니다: `a ?? (return c)`는 E0132). `a ?? return (c then 1 else 2)`로 쓴다. 저장소에는 없는 모양이다.
  - 문구: E0132의 지금 문구(`` `return` used as a value ``)는 `match` 전체를 가리킬 때 맞지 않는다. 고칠 때 정한다.
- (다)의 심층 검토 (2026-12-22, 사용자 요청; 두 번째 시험판, 커밋하지 않고 되돌림, macOS만):
  - 시험판: 파서 뒤에 트리를 한 번 훑어 자리를 정한다(세 파일 약 45줄). 자식이 "문장이거나 가지의 끝"인 자리: 프로그램·블록·`test`의 문장, `if`·`then … else`의 가지, `match` 절의 본문, `??`·`and`·`or`의 오른쪽, 함수의 본문, `for`의 본문. 그 밖의 자식은 모두 값 자리다. 값 자리에 끝까지 갈 수 없는 식이 있으면 그 식의 처음을 가리켜 E0132.
  - 새로 잡히는 것 열아홉 모양(모두 지금은 통과하고 둘러싼 연산이 결코 실행되지 않는다): 대입의 오른쪽(`x = match …`, `x = if …`, `x = c then …`, `_ = …`, 구조 분해), 인자와 이름 인자, 피연산자, 리스트·맵의 원소, 보간, `return`의 값, `if`의 조건, `match`의 대상, `for`의 대상, `assert`, 인덱스, 문장이 앞에 붙은 블록 `if`(`x = if c: print("a"); return 1 else: … ;;`).
  - 그대로인 것(되는 코드 스물두 가지): `p = get(m, "port") ?? return Err(…)`, `v = match r: Ok(v) => v; Err(e) => return Err(e) ;;`, `x = if c: return 1 else: 2 ;;`, 지키는 절 `if not c: return nil ;;`, 함수 끝의 문장 `match`·`if`·`then … else`(모든 가지가 `return`), `fn f(c) = c then return 1 else return 2`, `a ?? b ?? return 0`, `c and return 1`, `c or return 1`, 람다 본문, `a ?? if c: return 1 else: return 2 ;;`, `a ?? match …`, `c then 1 else d then return 2 else return 3`, 가지 안의 `if`, `match` 절 끝의 `then … else`, 안쪽 `fn`, `[c then 1 else return 0, 2]`, `(c then 1 else return 0)`, `test` 블록.
  - `.fung` 521개 가운데 달라지는 것 0개, 전체 시험 1662 통과 0 실패(매뉴얼 포함).
  - **괄호: E0132만 "괄호 바로 안"을 따로 센다.** 다른 자리 규칙은 모두 괄호를 뚫고 본다(돌려 확인): 문장 `(if c: print(1) ;;)`는 E0223이 아니고, `x = (if c: 1 ;;)`는 E0223, `(1 + c)` 문장은 E0234, `else (loop(n - 1))`은 꼬리 호출(100만 번), `-> int`의 `(c then 80 else "8080")`은 E0404, `(c then return 1 else return 2)` 뒤의 문장은 E0131. 그런데 `(return c)`만 E0132다. 이 줄은 D167의 처리 기록("괄호 바로 안은 그대로 E0132")과 파서 시험 두 줄에 있고, 까닭을 적은 결정은 없다.
  - 괄호를 그대로 세면(엄격) (다)가 맞는 프로그램 세 모양을 막는다: `x = a ?? (c then return 1 else return 2)`, `x = c then (d then return 1 else return 2) else 3`, `x = c and (d then return 1 else return 2)`. 모두 `return (d then 1 else 2)`로 고쳐 쓸 수 있고 저장소에는 없다.
  - 괄호가 자리를 바꾸지 않게 하면(투명) 그 셋이 통과하고, 지금 E0132인 `(return c)`·`a ?? (return c)`·`((return c))`가 통과한다(해가 없는 코드다). `(return c) + 1`·`(return c, 2)`·`(…) ?? 3`은 그대로 E0132다(괄호 밖의 자리가 값 자리). `(return c)` 뒤의 문장은 E0131이다. 저장소는 0개가 달라지고, 전체 시험은 1661 통과 1 실패(`parser::tests::return_stands_as_a_statement_or_ends_a_branch`의 `(return)`·`a ?? (return 1)` 두 줄: 괄호 규칙을 지키던 시험).
  - 시험판의 출력(문구는 임시):
```
error[E0132]: `return` used as a value
  --> c01.fung:2:7
  |
2 |   x = match c:
  |       ^
  |
 help: every branch of this expression returns, so it gives no value here: write it as a statement, or `return` one value chosen by the branches
```
- 결정: D177 (2026-12-22, 사용자 확정) (다)와 괄호 투명. 끝까지 갈 수 없는 식은 문장이거나 가지의 끝이고(E0132), 괄호는 자리를 바꾸지 않는다. 추천이 (가)에서 (다)로 바뀌었다. 까닭과 할 일은 `docs/plans/2026-12-22-full-review-fixes.md`. 아직 고치지 않았다.
- 처리: 결정 D177. 2026-12-22, `b39eb62c`. 끝까지 갈 수 없는 식(`return`, 모든 가지가 그런 `if`·`match`·`then … else`)을 값 자리에 쓰면 E0132, 괄호는 자리를 바꾸지 않는다(`a ?? (return c)`). 문구 `%s gives no value, and one is used here`. 문서 `functions.md`·`grammar.md`·`errors.md`, 골든 `return_places`·`err_return_every_branch`·`err_return_paren_operand`, 설계 03.

### SP112. 함수가 묶인 이름의 호출 검사가 튜플·리스트 패턴만 따라간다 — 결정, 낮음

쉬운 말로: 구조 분해로 받은 함수를 잘못 부르면, 튜플로 받았을 때는 컴파일 에러이고 맵이나 태그로 받았을 때는 실행해야 걸린다.

- 재현: `(f, g) = (x => x, len)` 뒤의 `f(1, 2)`는 종료 2(E0402). `{f} = {f: x => x}` 뒤의 `f(1, 2)`는 `ran`을 찍고 종료 1(E0402). `Ok(f) = Ok(x => x)`도 실행할 때다(태그는 다시 돌리지 않음).
- 명세 근거: `functions.md` "단 하나의 묶기가 이런 함수인 이름"과 예 `(f, g) = (x => x, len)`. 튜플과 리스트로 한정하는 말은 없다.
- 원인 위치: `resolve/call.rs` `bound_values`(약 447~465행)가 `Name`·튜플·리스트만 다룬다.
- 선택지: (가) 추천. `name = 함수` 꼴의 직접 묶기만 따라간다(가장 단순한 규칙, 명세의 예에서 튜플을 뺀다). (나) 리터럴의 구조 분해를 모두 따라간다. (다) 그대로.
- 실제 비용: 셋 다 실제 코드에서 같게 동작한다(함수를 리터럴에 담아 곧바로 구조 분해하는 코드는 드물다). 지침 7의 "똑같이 동작하면 규칙이 가장 단순한 것"이 (가)다.
- 결정을 물으며 다시 돌려 본 것 (2026-12-22, macOS만; 시험판은 커밋하지 않고 되돌림):
  - 지금 따라가는 모양은 더 잘게 갈린다: 튜플, 길이가 같은 리스트(`[f, ...rest] = [x => x, len]`도 우연히 같아서 따라감)는 컴파일 때이고, 길이가 다른 `[f, ...rest] = [x => x, len, str]`, 맵(`{f}`·`{f: g}`), 태그(`Ok(f)`)는 실행할 때다. 블록 안도 같다.
  - 에러의 때만 다른 것이 아니다: `s = sort` 뒤의 문장 `s(xs)`와 `(s, n) = (sort, 2)` 뒤의 `s(xs)`는 E0234인데, `{s} = {s: sort}` 뒤의 `s(xs)`는 종료 0으로 지나간다(버려지는 값은 실행할 때의 검사가 없다).
  - 패턴을 리터럴과 맞춰 보는 일은 다른 곳에서는 컴파일 때 하지 않는다: `[a, b] = 5`는 실행할 때 E0602다(D154). (나)는 컴파일러가 패턴 맞추기(맵의 키와 `...`, 태그와 인자 수, `...rest`)를 따라 하게 한다.
  - 실제 쓰임: 저장소의 `.fung`과 매뉴얼 원고에 함수를 리터럴에 담아 곧바로 구조 분해하는 줄은 0곳이다(글자 검색).
  - (가)의 시험판(튜플·리스트 갈래를 끔): `.fung` 521개 가운데 달라지는 것 0개, 전체 시험 1661 통과 1 실패(`resolve::tests::names_bound_to_a_function_are_checked`의 `(f, g) = (x => x, len)` 한 줄: 이 모양을 지키던 시험). 매뉴얼 예제는 그대로다(명세의 `(f, g) = …`는 산문).
  - (가)가 잃는 것: `(f, g) = (x => x, len)` 뒤의 틀린 호출이 실행할 때 E0402가 되고, `(s, n) = (sort, 2)` 뒤의 문장 `s(xs)`가 조용히 지나간다(지금의 맵과 같아진다).
- 결정: D178 (2026-12-22, 사용자 확정) (가). `이름 = 함수` 꼴의 직접 묶기만 따라간다. 까닭과 할 일은 `docs/plans/2026-12-22-full-review-fixes.md`. 아직 고치지 않았다.
- 처리: 결정 D178. 2026-12-22, `01f9d471`. `note_bound_functions`가 `이름 = 함수`만 따라간다(튜플·리스트 패턴을 따라가던 길 삭제). `functions.md`의 예 `(f, g) = (x => x, len)`을 고쳤다. 골든 `err_destructured_fn_call`, 설계 03.

### SP113. 명세에 남은 낡은 문장 둘 — 문서, 낮음

- `functions.md` 38행: "함수가 아닌 리터럴이 묶인 이름을 부르면(`f = 1` 뒤의 `f(2)`) 리터럴을 부르는 것처럼 컴파일 때 E0401이다". D164가 되돌린 D149의 문장이다. 실제는 `ran`을 찍고 종료 1(실행할 때 E0401)이고, `conditions.md`·`types.md`는 "이름은 따라가지 않는다"고 적는다.
- `results.md` 53행, `errors.md` 2198행, `prelude/strings.md` 94행: E0519가 막는 핸들에 "범위"가 들어 있다. 매뉴얼의 다른 곳에서 "범위"는 `0..3`이고 scope는 "태스크 범위"다. 범위 값은 글에 들어간다(`"items ${0..3}"`는 `items 0..3`). "태스크 범위"로 고친다.
- 처리: 2026-12-22, `01f9d471`. `functions.md`의 D149 문장을 지우고, `results.md`·`errors.md`·`prelude/strings.md`의 E0519 핸들 목록에서 "범위"를 "태스크 범위"로 고쳤다.

## 5. 앞단과 진단 (FE)

### FE86. 버려지는 `then … else`의 가지에 쓴 `for`가 `map`으로 돈다 — 버그, 낮음

쉬운 말로: 한 줄 조건식의 가지에 쓴 순회가 첫 실패에서 멈추지 않고 끝까지 돈 뒤에야 에러를 낸다.

- 재현 (종료 1):
```
fn rm(f) = f == "b" then Err("no " + f) else Ok(print("rm", f))
files = ["a", "b", "c"]
true then for f in files: rm(f) ;; else print("skip")
```
```
rm a
rm c
error[E0606]: discarded Err: "no b"
  note: element 2 of the discarded list (of 3)
```
  같은 것을 `if true: for f in files: rm(f) ;; else: print("skip") ;;`로 쓰면 `rm a` 뒤에 곧바로 E0606이다.
- 명세 근거: `blocks.md` "값을 아무도 쓰지 않는 자리(… 그런 자리의 `if`·`match` 가지의 끝과 `then … else`의 두 가지 …)의 값은 버려진다", `for.md` "값을 버리는 자리의 `for`는 리스트를 만들지 않고 `each`처럼 돌며".
- 원인 위치: `desugar.rs` `walk_node`의 `Head::Then`(약 177~188행)이 `discard`와 상관없이 두 가지를 값 자리로 걷는다. `resolve/value.rs`의 `Head::Then`(약 196행)은 가지에 그 자리를 넘긴다. 두 곳이 다르게 본다.
- 고치는 법: `Head::If`처럼 노드가 버려지면 가지도 버려지는 자리로 걷는다. SP107의 (나)·(다)를 고르면 이 항목은 함께 사라진다.
- 처리: 2026-12-22, `1283eb22`. D174로 없어졌다: `for`는 어느 자리에서나 `each`로 풀린다.

### FE87. 모듈 멤버로 부른 호출의 E0234가 소스에 없는 이름을 보인다 — 버그, 낮음

- 재현. `lib/fx.fung`에 `quiet = x => x`, `fn pure_one(s) = lower(s)`, `sh = pure_one`을 두고:
```
import "./lib/fx"
fx.quiet(1)
```
```
error[E0234]: the result of `fx.the function(…)` is computed and discarded
2 | fx.quiet(1)
  | ^^^^^^^^^^^^^^^
 help: `fx.the function` has no effect: …
```
  `fx.sh("a")`는 "the result of `fx.pure_one(…)`"라고 하고(`pure_one`은 호출 자리에 없다) 밑줄이 한 칸 넘친다. 목록으로 가져온 `quiet(1)`과 지역 이름 `q = fx.quiet; q(1)`은 쓴 이름을 보인다.
- 원인 위치: `resolve/effect.rs` `note_call`(약 166~182행)이 `Head::Field`에서 시그니처의 이름(람다·부분 적용은 `call::NAMELESS` = "the function", 별칭은 원래 함수의 이름)으로 `shown`을 만든다. 일곱 번째 점검 FE85(1)은 곧바로 부르는 리터럴만 고쳤다.
- 고치는 법: 쓴 그대로의 멤버 이름(`fx.quiet`)을 보이고 밑줄을 그 폭에 맞춘다.
- 처리: 2026-12-22, `821c1aaf`. `effect.rs` `note_call`이 `Head::Field` 호출을 쓴 그대로(`모듈.멤버`) 보인다. 시험 `loader.rs` `a_discarded_member_call_shows_the_member_as_written`.

### FE88. `match` 절의 덮임 검사가 튜플·리스트·맵 패턴에서는 여전히 절 수의 제곱이다 — 성능, 낮음 (일곱 번째 점검 FE84의 나머지)

- 측정 (`$F check`, 절 n개와 `_`): `(i, y) => y + i` 2,500개 0.38초, 5,000개 1.50초, 10,000개 7.70초. 리터럴 절은 선형이다(10,000개 0.04초, 40,000개 0.13초). 리스트 패턴 `[i, ...rest]`와 맵 패턴 `{kind: "k<i>", v}`도 제곱이다(영역 점검의 측정: 20,000개에 24초와 52초, 다시 돌리지 않음).
- 원인 위치: `resolve/pattern.rs` `Seen::first_cover`(약 311~320행)가 리터럴 패턴만 해시로 찾고 나머지는 앞 절을 하나씩 `covers`로 묻는다.
- 실제 비용: 손으로 쓴 코드에서는 보이지 않는다(구조 패턴 200개에 약 2 ms). 생성한 표에서만 보인다.
- 고치는 법: 모양(종류와 개수)과 리터럴 칸으로 앞 절을 나눠 담아, 덮을 수 있는 후보만 묻는다.
- 처리: 2026-12-22, `cc5e5462`. `resolve/pattern.rs`의 `Seen`이 구조 패턴을 첫 리터럴 조각의 자리와 값으로 색인한다(`parts`·`loose`·`others`). 8,000절: 튜플 3.65 s → 0.04 s, 리스트 3.67 → 0.06, 맵 8.09 → 0.06, 태그 3.82 → 0.05. 시험 `the_first_cover_is_found_as_by_asking_each`(색인 없는 길과 견줌), `perf.rs` `many_structured_arms_compile_in_linear_time`. 기록 `bench-languages.md` 4.14절. 브랜치 검토에서: 첫 리터럴 조각이 모든 절에 같으면(`('op, i, x)`, `{kind: "user", id: i}`, `Ok((1, i))`) 여전히 제곱이었다(8,000절 6~12 s). 절을 첫 조각이 아니라 그때까지 가장 적게 쓰인 조각 아래에 적는다(`own_parts`): 같은 사례 0.05~0.07 s.

### FE89. 진단의 작은 것들 — 정리, 낮음

1. **같은 블록에서 뒤에 묶는 이름을 읽을 때의 E0204.** 파일 최상위의 람다는 도움말이 정확하다("`later` is a file-level variable (assigned on line 2) that this function cannot see…"). 함수 안에서는 같은 실수에 도움말이 없거나 엉뚱한 이름을 권한다:
```
fn outer():
  f = () => later
  later = 1
  f()
;;
```
```
error[E0204]: undefined name `later`
 help: a similar name exists: `lower`
```
   `print(total)` 다음 줄의 `total = 1`도 "not found in this scope"뿐이다. 명세의 규칙은 "이름은 위에서 아래로 묶인다"이므로, 같은 블록(또는 바깥 블록)의 뒤에서 묶이는 이름이면 그 줄을 알린다. 원인 위치: `resolve.rs`의 E0204 도움말(약 860~880행).
2. **E0118의 도움말이 권하는 꼴이 늘 에러다.** `r = a..b..c` → "put the inner range in parentheses if you mean it". 따르면 `(a..b)..c`는 E0501(범위는 범위의 끝이 될 수 없다)이다. 도움말에서 괄호 권고를 뺀다(`diag/catalog.rs`).
3. **E0235의 도움말이 순서를 말하지 않는다.** 넓은 절 `(method, path) =>`가 좁은 절 `("GET", "/health") =>` 앞에 있을 때 도움말은 "remove one of the two arms, or join their bodies in one"이다. 듣는 고침은 좁은 절을 위로 옮기는 것이다(옮기면 된다). 두 패턴이 같지 않을 때는 "move this arm above line N"을 권한다.
- 처리: 2026-12-22, `8ed04e86`. (1) 뒤에서 묶이는 이름을 읽은 E0204가 그 줄을 알린다(`Resolver::bound_below`; 블록의 `hiding` 표가 prelude 이름만이 아니라 블록이 묶는 모든 이름을 적는다). 같은 함수 안이면 "below this line", 그 전에 만든 함수 안이면 "after this function is made". (2) E0118 도움말에서 괄호 권유를 뺐다. (3) 넓은 절이 좁은 절 앞에 있는 E0235의 도움말은 "move this arm above line N". 시험 `resolve/tests.rs` `a_name_read_above_its_binding_says_where_it_is_bound`·`helps_that_lead_somewhere`. `errors.md`의 E0204·E0118·E0235.

## 6. 컴파일러·바이트코드·VM 핵심 (VM)

### VM60. 함수를 부르지 않고 끝나는 가지가 죽은 값을 쥐어 `+`와 보간이 매번 복사한다 — 성능, 중간 (11-11 VM19·11-15 VM58의 귀결)

쉬운 말로: 상태를 `match`로 풀어 문자열을 이어 붙이는 `fold`가, 같은 일을 매개변수 패턴으로 쓴 것보다 수십 배 느리고 길이의 제곱으로 느려진다.

- 재현:
```
fn step(st, x):
  match st:
    (text, n) => (text + "line ${x}\n", n + 1)
  ;;
;;
total = parse_int(args[0])!
(out, count) = fold(0..total, ("", 0), step)
print(len(out), count)
```
  같은 일을 `fn step((text, n), x) = (text + "line ${x}\n", n + 1)`로 쓴 것, 절 안에 호출 하나를 넣은 것(`text + id("line ${x}\n")`)과 견준다:

| 반복 | `match`, 호출 없음 | 매개변수 패턴 | `match` + 호출 하나 |
|---|---|---|---|
| 100,000 | 1.04초 | 0.03초 | 0.03초 |
| 200,000 | 4.67초 | 0.06초 | 0.06초 |

- 바이트코드(`$F dump bytecode`, `step`): `LOADLOCAL 0 ; st` / `MATCH` / `MOVELOCAL 2 ; text` / … / `ADD` / `TUPLE 2` / `RETURN`. `CLEARLOCAL 0`이 없다. `st` 칸이 문자열을 품은 튜플을 여전히 쥐고 있어 문자열을 쥔 것이 둘이고, `ADD`는 제자리에서 늘리지 못하고 전체를 복사한다.
- 걸리는 다른 모양(영역 점검의 측정, 다시 돌리지 않음): 맵 상태와 보간(`{text, n} => {text: "${text}line ${x}\n", n: n + 1}`, 20만 번에 4.96초와 0.09초), 태그 상태 기계(`Normal(buf) => … Normal(buf + ch)`, 글자 28만 개에 0.82초와 0.06초), 본문이 `match`인 `fold` 람다. 리스트 붙이기는 5~9% 느릴 뿐이다(영속 벡터).
- 명세 근거: `scope.md` "값의 수명은 … 홀로 쥔 맵·리스트를 제자리에서 고치는 빠르기 … 에만 보인다". `manual/vm/10-values-and-memory.md` 213행 "함수를 부르지 않고 그대로 돌아가는 가지는 놓는 명령을 내지 않는다. 돌아가며 놓이고, 그 사이에 값을 볼 수 있는 것(함수 호출)이 없기 때문이다"는 틀렸다: 문자열·리스트의 `ADD`, `CONCAT`, `SLICE`도 값을 홀로 쥐었는지 본다. 같은 문장이 `docs/design/03-functions-and-patterns.md` 62행과 `moves.rs`의 머리 주석에 있다.
- 지침: 2·4. 같은 코드가 `match`가 꼬리 자리냐, 절 안에 호출이 있느냐에 따라 선형이기도 제곱이기도 하다.
- 원인 위치: `crates/fung-front/src/compiler/moves.rs` `calls`(약 605행). `Head::Call`·`Head::Import`만 "값이 놓이는 것을 볼 수 있다"로 세고, `Back::quiet`(약 463행)와 `Fwd::quiet`·`Fwd::enter`(약 653~660행)가 그것을 쓴다.
- 선택지(둘 다 영역 점검이 저장소 밖의 사본에서 고쳐 쟀다. 다시 돌리지 않음):
  - (가) 추천. 조용한 가지를 "읽기·리터럴·값 만들기만으로 된 가지"로 정한다(지금의 "호출이 없는 가지"를 뒤집어 적는다). `+`·보간·슬라이스가 든 가지는 호출이 든 가지와 같은 놓는 명령을 받는다. 사본의 결과: 위 재현 20만 번 4.61초 → 0.06초. 저장소의 fung 파일 298개에서 명령 12,921 → 12,933개(`CLEARLOCAL` 102 → 114), dump 5개가 달라진다. 생성기 30,000개 통과, VM58의 모양(지역 8,000개와 `return` 8,000개)은 그대로다.
  - (나) 조용한 가지라는 규칙을 없앤다. 재현은 고쳐지지만 VM58이 다시 열린다: 지역 2,000개와 `return` 2,000개에 명령 2,074,015개, 8,000개면 E0230이다. 추천하지 않는다.
  - (다) 조용한 절에서 `match`의 대상만 놓는다. 좁다: `body = doc.body` 뒤 `c then doc else {…, body: body + line}`의 죽은 `doc`을 놓친다. 예외 위의 예외다.
- (가)의 실제 비용: `+`·보간·슬라이스가 든 일찍 돌아가는 가지가 놓는 명령을 받는다(그 길에서만 실행된다). 알려진 한계 D170(가지 수 × 죽은 지역 수)의 범위가 "호출이 든 가지"에서 "호출·`+`·보간·슬라이스가 든 가지"로 넓어진다.
- 어느 쪽이든 위의 세 문장을 고친다.
- (가)를 이 저장소에서 다시 만들어 돌린 것 (2026-12-22, 사용자와 결정하며; 커밋하지 않고 되돌림, macOS만):
  - 시험판: `moves.rs` `calls`를 뒤집어 적었다(30줄). 아무것도 보지 못하는 것은 지역·전역·붙잡은 값·prelude 이름의 읽기, 리터럴, 함수 값이고, 튜플·리스트·맵·태그 만들기와 블록·`return`·`if`·`then … else`는 안을 본다. 그 밖(호출, 모든 연산자, 인덱스·필드·슬라이스, 보간, `??`, `match`)은 "볼 수 있다"로 센다. 새 연산에 제자리 고침이 생겨도 다시 열리지 않게 허용 목록으로 했다.
  - 시간(초, 10만 번 / 20만 번): `match`와 튜플 1.06 / 4.67 → 20만 번 0.08, 맵 상태와 보간 1.09 / 4.95 → 0.11, 본문이 `match`인 `fold` 람다 1.03 / 4.84 → 0.09, 태그 상태 기계(글자 32만 개) 0.88 → 0.09. 매개변수 패턴(0.08), 호출 하나를 넣은 것(0.09), 리스트 붙이기(0.11)는 그대로다.
  - 바이트코드: dump되는 `.fung` 312개에서 명령 13,452 → 13,475개(+23), `CLEARLOCAL` 108 → 131개, 11개 파일이 달라진다(`examples` 6, `tests/lang` 5). 표준 모듈(`extras`)은 `fung dump`로 세지 못했다(내부 import).
  - 전체 시험: 1661 통과 1 실패(`dumps_match_the_expected_output`: 위의 dump). 수명의 생성형 시험, 바이트코드 검증, 성능 시험(VM58의 모양 포함)은 통과한다.
  - 벤치마크(같은 바이너리에서 방식만 바꿔 15번의 중앙값): `fib`·`loop`·`str`·`map`·`list`·`chan`·`spawn` 모두 잡음 안(±1%, `map`은 ±4%로 흔들림). `text`·`regex`·`json`은 입력 데이터가 없어 재지 못했다.
  - 허용 목록이 치르는 것: 볼 수 없는 연산(비교, `and`·`or`)만 든 가지도 놓는 명령을 받는다(`Ok(n) => n > 0 and n < 65536`에 `CLEARLOCAL` 하나). 그 길에서만 실행되는 값싼 명령이다.
- 결정: D182 (2026-12-22, 사용자 확정) (가). 놓는 명령을 내지 않는 가지는 읽기·리터럴·값 만들기만으로 된 가지다(허용 목록). 까닭과 할 일은 `docs/plans/2026-12-22-full-review-fixes.md`. 아직 고치지 않았다.
- 처리: 결정 D182. 2026-12-22, `cc5e5462`. `compiler/moves.rs`의 `calls`를 허용 목록 `sees`로 바꿨다(읽기·리터럴·함수 값·값 만들기와 그것들로 된 블록·`return`·`if`·`then … else`만 조용하다). 20만 번 누적: 튜플 4.75 s → 0.06 s, 맵 4.96 → 0.08, 람다 4.87 → 0.06. extras의 명령 수 +0.6%(`CLEARLOCAL` 24개). 시험 `a_quiet_branch_only_reads_and_builds_values`, `perf.rs` `a_dead_match_subject_does_not_slow_appending`. 문서 `vm/10-values-and-memory.md`, 설계 03, open-questions(D170의 한계 문장).

### VM61. 인자 타입 에러(E0403)가 사용자 함수에서는 호출 자리가 아니라 매개변수를 가리킨다 — 버그, 중간

쉬운 말로: 타입을 적은 내 함수에 틀린 값을 넘기면 에러가 그 함수의 정의를 가리킨다. 넘긴 쪽이 꼬리 호출이면 어디서 넘겼는지가 에러에 없다.

- 재현 (종료 1):
```
fn area(w: num, h: num) = w * h
fn report(shape) = area(shape.w, shape.h)
fn main():
  print(report({w: 2, h: 3}))
  print(report({w: 2, h: "3"}))
;;
main()
```
```
error[E0403]: argument `h` must be num, got str
  --> x.fung:1:17
1 | fn area(w: num, h: num) = w * h
  |                 ^
 call path (innermost first):
   x.fung:1 area (1 tail call elided)
   x.fung:5 main
   x.fung:7 <entry>
```
  틀린 값을 넘긴 2행(`area(shape.w, shape.h)`)은 어디에도 없다. 꼬리 호출이 아니면 호출한 줄이 호출 경로의 둘째 줄에 나오지만 밑줄은 여전히 매개변수다.
- 같은 에러가 가리키는 곳이 셋이다: 컴파일 때(리터럴 인자)는 인자, 내장 함수는 호출 자리(`fn report(shape) = pad_left(shape.name, shape.w)`면 `pad_left(`), 사용자 함수는 매개변수 선언이다. 지침 2의 "내장 함수에만 있고 사용자 함수에는 없는 동작"이다.
- 명세 근거: `types.md` "표기한 타입이 아니면 **호출 자리에서** 멈춘다", "컴파일 때 같은 번호와 문구로 잡는다".
- 원인 위치: `crates/fung-vm/src/vm.rs`의 `Op::CheckType`(약 1110행)이 `self.here(fi)`, 곧 불린 함수의 프레임에서 에러를 만든다. 꼬리 호출은 부른 프레임을 이미 재사용했다.
- 고치는 법: 넘긴 인자는 인자를 묶을 때(`vm/call.rs`) 검사해 호출 자리를 가리킨다. 프롤로그의 `CHECKTYPE`은 기본값으로 채운 매개변수에만 남긴다. 매개변수의 자리는 노트로 붙인다("declared at …").
- 처리: 2026-12-22, `821c1aaf`. 인자 타입은 부르는 쪽에서 본다: `Task::check_given`(`vm/call.rs`)이 `call_op`·`start_call`에서 `RtProto.checks`를 보고 에러를 호출 자리에 둔다. 본문 머리의 `CHECKTYPE`은 기본값을 넣은 바로 뒤에만 남는다. 매개변수가 어디 있는지는 note로(``note: `h` is a parameter of `area`, declared at area.fung:1``: 선언의 파일과 줄을 호출 경로처럼 늘 적는다; 처음에는 "declared on line 1"이었는데, 브랜치 검토에서 그 줄이 에러가 가리키는 파일과 다른 파일의 것일 수 있고 이름 없는 `fn`이면 이름 자리가 비는 것이 드러나 `fa42e006` 뒤 커밋에서 고쳤다, `Proto.param_pos`). 꼬리 호출로 사라진 프레임에서도 호출 자리가 남는다. 시험 `m4_tests.rs` `a_wrong_argument_points_at_the_call`, 골든 `err_arg_type_tail_call`. 타입 붙은 호출 500만 번 0.45 s → 0.41 s. 문서 `errors.md` E0403, `types.md`, `vm/instructions.md`·`vm/09-closures.md`·`vm/internals.md`, 설계 06·09.

### VM62. 태스크 안에서 난 E0809가 상수 이름 대신 "`a global`"이라고 한다 — 버그, 낮음

- 재현 (종료 1):
```
import conc
fn check(host) = "${host}:${port}"
results = conc.pmap(["a", "b"], check, 2)
port = 443
print(results)
```
```
error[E0809]: `a global` is read before its assignment ran
2 | fn check(host) = "${host}:${port}"
  |                             ^^^^^^^^
```
  밑줄이 "a global"의 길이(8칸)라 줄 끝을 넘는다. 같은 프로그램을 `map(["a", "b"], check)`로 쓰면 "`port`"와 4칸이다.
- 지침 4: 에러의 문구가 어느 태스크가 그 코드를 돌리느냐에 달렸다.
- 원인 위치: `crates/fung-vm/src/vm.rs` `global_name`(약 1272행)이 지금 파이버의 프레임들에서 모듈의 `<main>` 프레임을 찾는다. 파일이 시작하는 중에 띄운 태스크의 파이버에는 그 프레임이 없다. `vm/deadlock.rs` `own_sender`(약 275행)에도 같은 찾기와 같은 대체 문구가 있다(돌리지 않음, 코드 읽기).
- 고치는 법: 전역의 이름을 프레임이 아니라 전역 표 옆에 둔다.
- 처리: 2026-12-22, `821c1aaf`. 전역 표가 이름을 함께 쥔다(`World.globals: Vec<(Globals, Vec<String>)>`, `global_name`): 어느 태스크에서 난 E0809도 상수의 이름을 말한다. 시험 `sched_tests.rs` `a_constant_read_too_early_is_named_in_any_task`, 골든 `err_constant_early_task`.

### VM63. 바이트코드를 설명하는 낡은 문장들 — 문서, 낮음

- `docs/design/09-implementation-plan.md` 167행: "`COALESCE L`(`??`) + `JUMP`". 지금은 `COALESCE L` 뒤에 오른쪽이 바로 오고 `JUMP`가 없다(`manual/vm/internals.md`·`instructions.md`는 맞다).
- `LOADSELF`: `manual/vm/instructions.md` 112행, `manual/vm/internals.md` 169행, `docs/design/09-implementation-plan.md` 140행은 "블록 안의 이름 있는 `fn`이 자기를 부를 때"라고 한다. 최상위 `fn fact(n) = … n * fact(n - 1)`도 `LOADSELF`를 낸다(`manual/vm/09-closures.md` 194행은 그렇게 적는다. 영역 점검의 dump, 다시 돌리지 않음).
- `docs/design/09-implementation-plan.md` 186행: "취소 확인은 `CALL`·`TAILCALL`·뒤로 가는 점프". 검증기가 앞으로 가지 않는 점프를 거절한다(VM41부터 릴리스 빌드도).
- VM60의 세 문장.
- 처리: 2026-12-22, `8ed04e86`(VM60의 세 문장은 `cc5e5462`). 설계 09의 `COALESCE`·`LOADSELF`·취소 확인 문장, `vm/instructions.md`·`vm/internals.md`의 `LOADSELF` 설명.

### VM64. 실행 루프에 남은, 닿을 수 없는 뒤로 점프 길 — 정리, 낮음

- `crates/fung-vm/src/vm.rs` 약 1034행 `Op::Jump`: `if arg <= ip { debug_assert!(false, "a backward JUMP"); self.tick_in(fi)?; … }`. 검증기가 실행 전마다 돌고(VM41) 앞으로 가지 않는 점프를 거절하므로 닿을 수 없다. `JUMP`마다 비교 하나가 남는다(재지 않았다. 잡음 아래일 것이다).
- 고치는 법: 가지를 지우고 `debug_assert!(arg > ip)`만 남긴다.
- 처리: 2026-12-22, `8ed04e86`. `Op::Jump`의 뒤로 가는 길을 지우고 `debug_assert!(arg > ip)`만 남겼다(검증기가 실행 전에 거절한다).

## 7. 값과 prelude (VA)

### VA76. `==`가 `nil`과 견줄 때도 왼쪽 값 전체를 걷는다 — 성능, 중간 (D116의 귀결)

쉬운 말로: 튜플이나 작은 맵으로 만든 연결 리스트·트리를 `l == nil then … else …`로 따라가면 걸음마다 남은 구조 전체를 훑는다. 길이의 제곱이 걸린다.

- 재현 (`(n, 다음)` 튜플로 만든 연결 리스트의 길이 세기):
```
fn cons(n, acc) = n == 0 then acc else cons(n - 1, (n, acc))
fn length(l, n) = l == nil then n else match l: (_, rest) => length(rest, n + 1) ;;
fn length_m(l, n) = match l:
  nil => n
  (_, rest) => length_m(rest, n + 1)
;;
```
  측정(길이 10,000 / 20,000 / 40,000): `l == nil`로 쓴 것은 0.27초 / 1.26초 / 3.93초, `match`로 쓴 것은 1 ms / 5 ms / 4 ms.
- 표현에 따라 갈린다(지침 4에 가깝다): 원소 33개 이상인 리스트는 노드의 기억으로 곧바로 답하고, 리스트 32개 이하·맵 16개 이하·튜플·태그로만 된 구조는 `==`마다 훑는다. 30×30 격자의 `wide == nil`이 기준의 130배다(영역 점검의 측정, 다시 돌리지 않음).
- 원인 위치: `crates/fung-vm/src/value/compare.rs` `check_fns`(약 81행)가 `a.holds_fn() && b.holds_fn()`으로 왼쪽을 먼저 훑는다. `eq`(약 199행)가 늘 부르고, 같은 객체인지와 첫 차이를 보는 것보다 앞이다. D116(두 쪽이 다 함수를 품으면 E0501)을 넣으며 생겼다.
- 고치는 법(뜻은 그대로): 싼 쪽부터 묻는다. 한쪽이 컬렉션도 함수도 아니면(`nil`, 수, 문자열, 심볼) 다른 쪽을 훑지 않고 통과한다. 한쪽이 비었거나 기억으로 답하는 쪽이면 그쪽을 먼저 묻는다.
- 같은 뿌리(이 항목에서 고치지 않는다): `swap`·`reset`·`send`·버려지는 값의 `Err` 찾기도 작은 컬렉션으로만 된 구조를 매번 훑는다(깊이 16의 트리에 0.4~0.9 ms, 영역 점검의 측정). 작은 컬렉션에도 기억을 두는 것은 설계 변경이라 따로 본다.
- 처리: 2026-12-22, `cc5e5462`. `value/compare.rs` `check_fns`가 아무것도 쥐지 않은 쪽을 먼저 묻는다: `큰 리스트 == nil`이 왼쪽을 걷지 않는다(100만 원소 × 반복 3.74 s → 0.01 s). 시험 `perf.rs` `comparing_with_nil_does_not_walk_the_other_side`.

### VA77. `sym(s)`가 렉서가 거절하는 이름을 받는다 — 버그, 낮음

쉬운 말로: 바깥에서 온 글에 보이지 않는 글자가 끼어 있으면 `sym`이 `'ok`와 똑같이 찍히지만 `'ok`가 아닌 심볼을 만든다.

- 재현 (종료 0):
```
state = "ok\u{200d}"
s = sym(state)
print(s, s == 'ok, match s: 'ok => "matched"; _ => "fell through" ;;)
```
  `'ok false fell through`를 찍는다(첫 낱말 뒤에 U+200D가 붙어 있다). 같은 이름을 리터럴로 쓰면 E0101이다. U+200C·U+034F·U+FE0F·U+E0100·U+115F·U+3164도 같다(영역 점검의 재현, 다시 돌리지 않음).
- 명세 근거: `prelude/convert.md`의 `sym` "받는 문자열은 심볼 리터럴이 `'` 뒤에 받는 것과 같다", `lexical.md` "보이지 않는 글자는 이름과 심볼에 들어가지 않는다(E0101)".
- 원인 위치: `crates/fung-vm/src/prelude/convert.rs` `is_name`(약 174행)에 렉서의 `!unicode::is_invisible(c)`(`lexer.rs` `is_ident_start`·`is_ident_part`)가 없다. 로더가 파일 이름에 쓰는 `lexer::is_name`(약 421행)도 이어지는 글자에 같은 검사가 없다(돌리지 않음, 코드 읽기).
- 고치는 법: 이름 판정 함수 하나를 `fung_front::unicode`에 두고 렉서·`sym`·로더가 함께 쓴다. `sym`은 E0513.
- 처리: 2026-12-22, `821c1aaf`. 이름의 규칙을 `fung_front::unicode::{starts_word, continues_word, is_word}` 하나로 모아 렉서·`sym`·로더가 함께 쓴다: `sym`이 보이지 않는 글자가 든 이름을 거절한다. 골든 `err_sym_invisible`.

### VA78. 가장 작은 기간은 값으로는 있는데 쓸 수도 되읽을 수도 없다 — 결정, 낮음

- 재현: `d = 0s - 1ms * 9223372036854 - 0.000001ms * 775808`은 `-2562047h47m16s854.775808ms`로 찍힌다. `parse_dur(str(d))`는 `Err`("a duration holds up to 2562047h47m16.854775807s"), 리터럴 `-2562047h47m16s854.775808ms`는 E0135다. 정수는 된다: `-9223372036854775808`과 `parse_int("-9223372036854775808")`.
- 지침 2(같은 것이 타입에 따라 다르다): 파서가 정수의 가장 작은 값만 따로 받는다(`parser/expr.rs` `is_min_int_magnitude`).
- 선택지: (가) 추천(확신 낮음). 정수처럼 리터럴과 `parse_dur`가 그 값을 받는다. (나) 기간의 범위를 대칭으로 하고 그 값에 닿는 산술은 E0503. (다) 그대로.
- 실제 비용: 어느 쪽이든 실제 코드에는 닿지 않는다(−292년). 찍은 값이 되읽히지 않는 값은 점검한 9,520개 가운데 이것 하나다.
- 결정을 물으며 다시 돌려 본 것 (2026-12-22, macOS만; 시험판은 커밋하지 않고 되돌림):
  - 그 값은 산술로만 생기고, 생긴 뒤에는 부호를 바꿀 수 없다: `-d`, `0s - d`, `d * -1`, `d / -1`이 모두 E0503이다. 다른 모든 기간은 네 가지가 된다.
  - 명세는 기간의 범위를 "약 292년"이라고만 적고(`lexical.md`), `parse_dur`의 에러는 "a duration holds up to 2562047h47m16.854775807s"라고 한다. 음수 쪽이 1 ns 더 넓다는 말은 어디에도 없다. 정수는 범위를 적고(`errors.md` E0135) 가장 작은 값의 리터럴에 단서를 붙인다: "빼기 기호와 한 덩어리일 때만 된다. 그 수에 `**`·인덱스·호출·`!`·`?`가 바로 붙으면 … E0135". (가)는 이 단서를 기간에도 하나 더 둔다(렉서의 특별한 크기, 파서의 `-` 처리, `parse_dur`).
  - (나)의 시험판(`value/dur.rs`·`value/time.rs`에서 기간을 만드는 여섯 자리가 가장 작은 i64를 E0503으로; 15줄): 재현의 식은 `- 0.000001ms * 775808`에서 E0503. 가장 작은 기간은 `-2562047h47m16s854.775807ms`이고 `-d`·`0s - d`·`d * -1`·`d / -1`·`parse_dur(str(d))`가 모두 된다. `.fung`과 매뉴얼은 그대로이고, 전체 시험은 1659 통과 3 실패(`Dur(i64::MIN)`을 직접 만들어 경계를 시험하던 단위 시험 셋: `dur_div_by_int_is_exact`, `duration_and_float_arithmetic_is_exact`, `time_arithmetic_stops_at_the_range`).
  - (가)는 만들어 보지 않았다.
- 결정: D179 (2026-12-22, 사용자 확정) (나). 기간의 범위는 대칭이다. 추천이 (가)에서 (나)로 바뀌었다. 까닭과 할 일은 `docs/plans/2026-12-22-full-review-fixes.md`. 아직 고치지 않았다.
- 처리: 결정 D179. 2026-12-22, `3cfb33a4`. `value/dur.rs`의 `fit`이 모든 기간 산술의 결과를 대칭 범위에 맞춘다(아래로 넘치면 E0503). 골든 `dur_range`·`err_dur_below_range`. 문서 `lexical.md`·`values.md`·`errors.md` E0503, 설계 02.

### VA79. 리스트 인자의 틀린 원소가 함수에 따라 E0403이고 E0506이다 — 결정, 낮음 (D165·D173의 나머지)

- 재현 (모두 종료 1): `from_bytes([1, "a"])`는 `E0403 argument xs must be a list of bytes (ints from 0 to 255), got a list holding str`, `exec(["echo", 1])`은 `E0403 … got a list holding int`. `sum([1, "a"])`는 `E0506 cannot sum str`, `flatten([[1], "a"])`는 `E0506 cannot flatten an element of type str`.
- 지침 2 "한 규칙은 한 에러 번호". D165·D173이 내장 함수의 인자 에러 약 31개를 E0403으로 옮겼고, prelude에서 E0506을 내는 것은 이 둘만 남았다(`prelude/collections.rs` 약 692·905행). `errors.md`의 E0506이 둘을 적고 있어 버그가 아니라 결정이다.
- 선택지: (가) 추천. `sum`·`flatten`의 원소 에러도 E0403("got a list holding T")이다. E0506은 연산자(`-x`, 펼침)만 남는다. (나) 그대로.
- 실제 비용: (나)는 아무것도 깨지 않고 번호 하나를 더 알아야 할 뿐이다. (가)는 문구 둘이 바뀐다(도움말은 그대로 둘 수 있다).
- 결정을 물으며 다시 돌려 본 것 (2026-12-22, macOS만; 코드는 건드리지 않음): 리스트의 원소가 틀렸을 때 내장 함수가 내는 번호를 모두 돌려 보았다.
  - 함수가 원소에 거는 조건: `from_bytes`·`exec`·`path.join`은 E0403(`got a list holding T`), `sum`·`flatten`은 E0506. 이 다섯이 전부다.
  - 원소에 하는 연산이 제 규칙을 가진 것은 그 규칙의 번호다: `sort`·`min`·`max`·`sort_by`는 E0501(비교), `join`은 E0519(글에 넣기), `filter`·`any`는 E0505(불), `group_by`는 E0514(맵 키), `json.stringify`는 E0513, `try_map`은 E0605. `sum([1s, 1])`도 E0501(`+`의 규칙)이다. 이것들은 그대로다.
  - `sum`은 `+`의 접기가 아니다: `sum(["a", "b"])`·`sum([[1], [2]])`는 `+`가 되는 타입인데 E0506이다. 곧 "수와 기간만"은 `sum`이 인자에 거는 조건이다.
  - E0506이 남는 곳: 단항 `-`와 펼침(`f(...5)`)뿐이다(둘 다 연산자).
  - 바뀌는 범위: 골든 셋(`err_sum_list`·`err_sum_str`·`err_flatten_scalar`), 기대 출력 둘, `errors.md`의 E0506 설명, `collections.md`의 두 함수.
  - 고칠 때 정할 것: `sum`·`flatten`은 범위와 받는 끝도 받으므로 "a list of …, got a list holding T"라는 지금 문구가 받는 끝에는 맞지 않는다. 다섯 함수에 두루 맞는 문구 하나를 실제 출력을 보고 정한다.
- 결정: D180 (2026-12-22, 사용자 확정) (가). `sum`·`flatten`의 원소 에러도 E0403이다. 까닭과 할 일은 `docs/plans/2026-12-22-full-review-fixes.md`. 아직 고치지 않았다.
- 처리: 결정 D180. 2026-12-22, `3cfb33a4`. `nat::wrong_item`: ``argument `xs` must be a list, range or receiver of <…>, got a <list|range|receiver> holding <T>``. `sum`·`flatten`·`from_bytes`가 쓴다. 골든 `err_sum_list`·`err_sum_str`·`err_flatten_scalar`가 E0403으로. 문서 `errors.md` E0506·E0403, `collections.md`, 설계 06.

### VA80. 컬렉션을 받는 함수 가운데 `from_bytes`만 범위를 받지 않는다 — 결정, 낮음

- 재현 (종료 2): `print(from_bytes(65..70))` → `E0403 argument xs must be list, got range`. 매뉴얼(`prelude/strings.md` 814행)이 돌아가는 길을 적는다: `from_bytes(map(65..70, b => b))`.
- 내장 함수 표(`spec/builtins.txt`)에서 원소를 훑는 함수 22개(`map`·`filter`·`fold`·`sum`·`join`·`sort`·`zip`·`take` 등)는 모두 `list | range | receiver`를 받는다. `list`만 받는 것은 `from_bytes`, `exec`의 `cmd`, `conc.fan_in`의 `rxs`인데, 뒤의 둘은 원소가 문자열과 받는 끝이라 범위가 올 수 없다. 범위가 뜻이 있는데 받지 않는 것은 `from_bytes` 하나다(지침 2 "리스트냐 범위냐").
- 선택지: (가) 추천. `from_bytes`도 `list | range | receiver`를 받는다. (나) 그대로.
- 실제 비용: (나)는 `from_bytes(97..=122)`(알파벳 만들기)에서 컴파일 에러를 보고 `map`으로 돌아가는 한 번이다. (가)는 매개변수 표 한 줄이다.
- 결정을 물으며 다시 확인한 것 (2026-12-22, macOS만; 코드는 건드리지 않음):
  - 매개변수 표에서 `list | range | receiver`를 받는 매개변수는 23개이고, `list | range`만 받는 것은 없다. `list`만 받는 것은 `from_bytes`의 `xs`, `exec`의 `cmd`, `conc.fan_in`의 `rxs`, 소켓의 `alpn`(문자열의 목록)이다. `len`은 받는 끝을 받지 않는다(길이가 없다).
  - D77(2026-11-11)이 선을 그었다: 범위는 "함수의 입력으로만 리스트처럼" 쓴다. `from_bytes`는 그 선의 안쪽인데 빠져 있다.
  - (가)는 지금 되는 코드를 바꾸지 않는다: 지금 E0403인 `from_bytes(범위)`·`from_bytes(받는 끝)`이 될 뿐이다. 저장소에 이 에러를 지키는 시험은 없고 매뉴얼의 한 문장(`strings.md` 814행)이 돌아가는 길을 적고 있다.
  - 구현은 표 한 줄이 아니다: `from_bytes`는 리스트를 조각으로 읽는 제 코드(`prelude/strings.rs` `FromBytes`)를 쓴다. 다른 컬렉션 함수가 쓰는 순회(`sum`의 `Collect`)로 옮긴다.
  - 그대로 두는 것: `exec`의 `cmd`·`fan_in`의 `rxs`·`alpn`은 `list`다. 원소가 문자열·받는 끝이라 범위는 올 수 없고, 받는 끝으로 명령줄을 넘기는 코드는 현실에 없다(지침 7).
- 결정: D181 (2026-12-22, 사용자 확정) (가). `from_bytes`도 `list | range | receiver`를 받는다. 까닭과 할 일은 `docs/plans/2026-12-22-full-review-fixes.md`. 아직 고치지 않았다.
- 처리: 결정 D181. 2026-12-22, `3cfb33a4`. `from_bytes`의 `xs`가 `list | range | receiver`(리스트는 조각 길 그대로, 나머지는 `Collect`). `spec/builtins.txt`, `strings.md`, 골든 `bytes`·`err_from_bytes_range`, 설계 02.

### VA81. `"" in s`의 에러가 연산자에 없는 인자 이름 `x`를 말한다 — 정리, 낮음

- 재현 (종료 1): `name = ""` 뒤의 `print(name in line)` → `error[E0403]: argument x must be a non-empty str, got ""`.
- 번호는 명세대로다(`operators.md`: `"" in s`는 E0403). 문구가 지운 함수 `contains(c, x)`(D148)의 매개변수 이름을 쓴다. 원인 위치: `crates/fung-vm/src/value/index.rs` `contains`(약 353행). 연산자에 맞는 문구로 고친다(예: "the text to find with `in` must be non-empty").
- 처리: 2026-12-22, `8ed04e86`. 번호와 이름은 그대로 두고(E0403의 문구 틀이 인자 이름을 요구하고, 명세가 연산자를 `x in c`로 적는다) 도움말을 붙였다: "`x in s` looks for the text `x` in the string `s`, and an empty text is in every string". 시험 `value/map_tests.rs`. 문구는 확신이 낮아 결정 문서 3절에 적었다.

