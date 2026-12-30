---
lede: 여러 일을 동시에 진행한다. 태스크는 태스크 범위(<code>scope</code>·<code>supervise</code>) 안에서만 띄우고, 범위는 안의 태스크가 모두 끝나야 돌아온다. 태스크 사이의 값은 채널로 주고받고, 나누는 상태는 <code>atom</code>에 둔다. 병렬 <code>map</code> 같은 도우미는 <a href="../modules/conc.html"><code>conc</code> 모듈</a>에 있다.
description: fung prelude 동시성: scope, supervise, spawn, await, timeout, cancel, channel, send, recv, recv_now, send_now, wait_closed, close, stop_signal, request_stop, atom, swap, reset, deref, sleep.
---
# 동시성

## 태스크와 동시성 {#concepts}

스크립트가 하는 일의 대부분은 **기다림**이다. 서버 열 대에 `ssh`로 명령을 보내면 각 서버가 답할 때까지 기다리고, URL 스무 개를 확인하면 응답마다 기다린다. 하나씩 차례로 하면 기다리는 시간이 모두 더해진다. **동시성**(concurrency)은 하나를 기다리는 동안 다른 일을 진행해서 기다림을 겹치는 것이다. 열 대에 동시에 보내면 전체 시간은 가장 느린 한 대만큼이 된다.

fung에서 동시에 진행하는 일 하나를 **태스크**(task)라고 한다. 태스크는 운영체제 스레드가 아니다. 실행 스레드 하나가 모든 태스크를 차례로 돌리고, 태스크가 기다리는 일(외부 명령, 소켓, `sleep`, 채널)을 만나면 그 태스크를 잠시 세워 두고 다른 태스크를 돌린다([런타임](../../vm/internals.html#concurrency)). 그래서 태스크는 가볍고(수천 개도 괜찮다), 한 순간에는 한 태스크의 코드만 돈다. 계산만 하는 일을 여러 CPU에 나눠 빠르게 하는 **병렬성**(parallelism)은 목표가 아니다. 목표는 기다림을 겹치는 것이다.

```fung run
import time

start = time.monotonic()
results = scope(fn(s):
  tasks = map(["web-1", "web-2", "web-3"], h => spawn(s, fn():
    sleep(300ms)
    "${h} ok"
  ;;))
  map(tasks, t => await(t)!)
;;)!
print(results)
print("faster than one by one:", time.monotonic() - start < 900ms)
```

세 태스크가 300ms씩 기다리지만 기다림이 겹치므로 전체는 300ms 남짓이다.

### 태스크 범위: 태스크는 혼자 떠돌지 않는다 {#structured}

fung의 태스크는 언제나 **태스크 범위**(scope) 안에서 태어난다. [`scope(f)`](#fn-scope)가 범위를 열고, 그 안에서 [`spawn(s, g)`](#fn-spawn)으로 태스크를 띄운다. 범위는 본문과 그 안의 모든 태스크가 끝나야 돌아온다. 이것을 **구조적 동시성**(structured concurrency)이라고 한다. 덕분에 세 가지가 보장된다.

- 범위가 돌아온 뒤에는 그 안의 태스크가 하나도 남아 있지 않다. 몰래 뒤에서 도는 태스크가 없다.
- 태스크가 런타임 에러로 죽으면 그 에러는 언제나 범위를 연 코드로 간다. 실패가 사라지지 않는다.
- 범위를 취소하면 그 안의 모든 것이 취소된다. 기한([`timeout`](#fn-timeout))도 범위 단위로 걸린다.

### 값을 나누는 법 {#sharing}

fung의 값은 불변이라 태스크 사이에 그냥 넘겨도 안전하다. 태스크에 일을 줄 때는 람다가 붙잡은 값으로 주고, 결과는 [`await`](#fn-await)로 받는다. 태스크끼리 계속 값을 주고받아야 하면 **채널**(channel)을 쓴다. 한쪽 끝에서 [`send`](#fn-send)한 값을 다른 끝에서 [`recv`](#fn-recv)로 받는다. 여러 태스크가 함께 읽고 바꾸는 상태가 꼭 필요하면 [`atom`](#fn-atom)에 둔다.

### 기다림의 실패 {#errs}

실행 중에 실패할 수 있는 함수는 결과값을 돌려준다([결과값](../language/results.html)). `scope`·`supervise`·`await`·`timeout`은 넘긴 함수의 값을 내주지만 런타임이 `Err`(취소, 시간 초과, 태스크의 죽음)를 만들 수 있으므로, 성공하면 그 값을 `Ok`로 감싼다. 그래서 `await(t)!`·`scope(…)!`가 함수가 무엇을 돌려주든 되고, 함수가 돌려준 `Err`는 `Ok(Err(e))`로 런타임의 `Err`와 구별된다.

이 페이지에서 `Err({kind: 'timeout})`처럼 `kind`만 적은 것은 값의 종류를 줄여 적은 것이다. 실제 값에는 다른 `Err`처럼 `message`도 있어서 `e.message`를 그대로 찍을 수 있다: 시간 초과는 `"timed out after 2s"`, 취소는 `"cancelled"`, 닫힌 채널은 `"channel closed"`. 맵 패턴은 적은 키만 있는 맵에 맞으므로 다른 키는 `...`로 열어 `Err({kind: 'timeout, ...}) => …`으로 가른다.

```fung run
r = timeout(() => sleep(1s), 10ms)
print(r)
match r:
  Err({kind: 'timeout, ...}) => print("slow")
  _                          => print("done")
;;
```

## 태스크 범위와 태스크 {#tasks}

:::fn scope(f: fn)

태스크 범위를 열고 `f(s)`를 부른다. 본문과 그 안의 태스크가 모두 끝나면 본문의 결과를 `Ok`로 감싸 돌려준다.

#### 설명

`s`는 태스크 범위 핸들이고, [`spawn(s, g)`](#fn-spawn)으로 이 범위에 태스크를 띄울 때 쓴다. `scope`는 본문 `f(s)`가 끝난 뒤에도 띄운 태스크가 모두 끝날 때까지 기다린다. 결과는 `Ok(본문의 반환값)`이다. 취소되면 런타임이 `Err`를 만들므로 결과는 늘 결과값이다([기다림의 실패](#errs)). 태스크의 결과가 필요하면 본문에서 `await`한다.

**실패**: 태스크 하나가 런타임 에러로 죽으면 태스크 범위는 나머지 태스크와 본문을 취소하고, 모두 멈추기를 기다린 뒤 그 에러를 `scope`를 부른 자리에서 다시 낸다. 에러에는 `note: scope opened at …`가 붙어 어느 범위였는지 알려 준다. 함수가 `Err` **값**을 돌려준 것은 실패가 아니다(그냥 결과다: `Ok(Err(e))`). 한 태스크의 실패가 다른 태스크를 멈추지 않게 하려면 [`supervise`](#fn-supervise)를 쓴다.

**취소**: `cancel(s)`로 취소된 태스크 범위는 `Err({kind: 'cancelled})`를 돌려준다. 본문에서 스스로 `cancel(s)`하면 본문도 그 자리에서 멈춘다.

#### 매개변수

- `f`: 태스크 범위 핸들 `s`를 받는 함수.

#### 돌려주는 값

`Ok(본문 f(s)의 결과)`. 취소되었으면 `Err({kind: 'cancelled})`.

#### 에러

안의 태스크나 본문의 런타임 에러를 다시 낸다. 효과 없는 함수만 넘긴 호출은 결과를 계산할 뿐이라, 문장으로 쓰면 컴파일 에러 E0234다([블록](../language/blocks.html)): `scope(_s => 1 + 1)`.

#### 예제

**두 태스크의 결과 모으기**

```fung run
r = scope(fn(s):
  a = spawn(s, () => 6 * 7)
  b = spawn(s, () => 1 + 1)
  [await(a)!, await(b)!]
;;)
print(r)
```

**결과를 기다리지 않아도 태스크 범위가 기다린다**

```fung run
scope(fn(s):
  spawn(s, fn():
    sleep(50ms)
    print("slow task done")
  ;;)
  print("body done")
;;)
print("scope returned")
```

**태스크 하나의 실패가 태스크 범위 전체를 멈춘다**

```fung run exit=1 error=E0803
scope(fn(s):
  spawn(s, fn():
    sleep(10ms)
    fail("worker died")
  ;;)
  spawn(s, fn():
    sleep(1s)
    print("never printed")
  ;;)
;;)
print("not reached")
```

두 번째 태스크는 취소되어 찍지 못한다.

**Err 값은 실패가 아니다**

```fung run
print(scope(fn(s):
  t = spawn(s, () => parse_int("x"))
  await(t)
;;))
```

바깥 `Ok`는 `scope`의, 그 안의 `Ok`는 `await`의 것이다. 태스크 함수가 돌려준 `Err`는 그 안에 그대로 있다.

#### 같이 보기

[`spawn`](#fn-spawn), [`await`](#fn-await), [`supervise`](#fn-supervise), [`conc.pmap`](../modules/conc.html#fn-conc-pmap)

:::

:::fn supervise(f: fn, on_fail: fn)

`scope`와 같지만 태스크의 런타임 에러가 다른 태스크나 본문에 번지지 않고 `on_fail(e)`로 간다.

#### 설명

서버 여러 대를 확인할 때처럼 하나가 실패해도 나머지는 끝까지 해야 할 때 쓴다. 태스크가 런타임 에러로 죽으면 `on_fail(e)`가 불린다. `e`는 `{kind: 'error, code, message, at}` 맵이다: 에러 번호(`"E0803"`), 메시지, 난 곳(`"deploy.fung:3"`). 그 태스크를 `await`하면 같은 맵을 담은 `Err(e)`를 받는다. 다른 태스크와 본문은 계속 돈다.

`on_fail`은 실패가 일어난 순서대로 하나씩 돈다. `on_fail`의 결과는 버리므로 `Err`를 돌려주면 E0606이고, `on_fail`이 런타임 에러를 내도(인자를 받지 않는 함수라 부를 수 없을 때도) 태스크 범위가 실패한다. 그 에러에는 `on_fail`이 처리하던 실패가 ``note: `on_fail` failed while handling error[E0803]: … (at …)``로 붙어, 원래 실패가 가려지지 않는다. 범위가 취소되어 처리하지 못한 실패는 `task failed:`로 보고되고 종료 코드가 1이 된다.

본문 자체의 런타임 에러는 `on_fail`로 가지 않고 `scope`처럼 태스크 범위를 실패시킨다.

#### 매개변수

- `f`: 태스크 범위 핸들 `s`를 받는 함수.
- `on_fail`: 실패 맵 `e`를 받는 함수.

#### 돌려주는 값

`Ok(본문 f(s)의 결과)`. 취소되었으면 `Err({kind: 'cancelled})`.

#### 에러

본문이나 `on_fail`의 런타임 에러, `on_fail`이 돌려준 `Err`(E0606). 효과 없는 함수만 넘긴 호출은 결과를 계산할 뿐이라, 문장으로 쓰면 컴파일 에러 E0234다([블록](../language/blocks.html)).

#### 예제

**하나가 죽어도 나머지는 돈다**

```fung run
supervise(fn(s):
  spawn(s, () => fail("boom"))
  spawn(s, () => print("still runs"))
;;, e => eprint("handled: ${e.message}"))
```

**실패 맵과 await**

```fung run
r = supervise(fn(s):
  t = spawn(s, () => 1 / 0)
  await(t)
;;, e => print("on_fail:", e.code, e.message))
print(r)
```

**모두 해 보고 실패만 모으기**

```fung run
hosts = ["web-1", "web-2", "web-3"]
r = supervise(fn(s):
  tasks = map(hosts, h => spawn(s, () => h == "web-2" then fail("${h} unreachable") else "${h} ok"))
  map(tasks, await)
;;, _ => nil)!
print(r |> filter(is_ok) |> map(x => x!))
print(r |> filter(is_err) |> len, "failed")
```

`on_fail`이 아무것도 하지 않아도 실패한 태스크의 결과는 `Err`로 남는다.

#### 같이 보기

[`scope`](#fn-scope), [`await`](#fn-await), [`conc.retry`](../modules/conc.html#fn-conc-retry)

:::

:::fn spawn(s: scope, f: fn)

태스크 범위 `s` 안에서 `f()`를 새 태스크로 띄우고 태스크 핸들을 돌려준다.

#### 설명

`f`는 인자 없는 함수다. 보통 그 자리의 람다로 쓰고, 태스크에 줄 값은 람다가 붙잡게 한다: `spawn(s, () => check(host))`. `spawn`은 곧바로 돌아오고, 태스크는 지금 태스크가 차례를 넘길 때 돈다. 차례는 기다리는 자리(`await`, `recv`, `sleep` 등)와 호출 1,000번마다 넘어간다. 돌려받은 핸들(`<task>`, `type_of`는 `'task`)로 [`await`](#fn-await)하거나 [`cancel`](#fn-cancel)한다.

태스크 범위가 기다리는 동안에는 태스크 안에서도 같은 범위에 `spawn`할 수 있다(일감이 일감을 낳는 경우). `scope(`가 이미 돌아온 범위에 `spawn`하면 E0706이다([`cancel`](#fn-cancel)도 같다). 범위 핸들을 범위 밖으로 들고 나가도 쓸 수 없다는 뜻이다.

태스크의 함수가 `Err`를 돌려주면(`Err`가 든 값도) 누군가 `await`로 읽어야 한다. 핸들을 버려 아무도 읽을 수 없게 되면 버려진 `Err`처럼 E0607로 범위가 실패한다([`await`](#fn-await)). 결과가 필요 없는 일이면 함수를 `nil`로 맺는다: `spawn(s, fn(): _ = fs.remove(p); nil ;;)`.

#### 매개변수

- `s`: 태스크 범위 핸들(`scope`·`supervise`의 `f`가 받은 것).
- `f`: 인자 없는 함수.

#### 돌려주는 값

태스크 핸들.

#### 에러

닫힌 태스크 범위면 런타임 에러 E0706(`` `spawn` on a closed scope ``). 함수가 돌려준 `Err`를 아무도 읽지 않으면 이 자리를 가리키는 E0607(`task's Err was never awaited`)로 범위가 실패한다. 함수의 결과가 그 태스크 자신의 핸들에 닿으면(채널을 거쳐 받은 자기 핸들을 돌려줌) 해제할 수 없는 고리라 E0709로 실패한다.

#### 예제

**리스트의 원소마다 태스크**

```fung run
squares = scope(fn(s):
  tasks = map(1..=4, n => spawn(s, () => n * n))
  map(tasks, t => await(t)!)
;;)!
print(squares)
```

**닫힌 태스크 범위**

```fung run exit=1 error=E0706
leaked = scope(s => s)!
spawn(leaked, () => 1)
```

#### 같이 보기

[`scope`](#fn-scope), [`await`](#fn-await), [`cancel`](#fn-cancel)

:::

:::fn await(t: task)

태스크가 끝나기를 기다려 그 결과를 돌려준다: `Ok(함수의 값)`, 또는 런타임의 `Err`.

#### 설명

- 정상으로 끝났으면 `Ok(태스크 함수의 반환값)`. 함수가 `Err`를 돌려줬으면 `Ok(Err(e))`다.
- 런타임 에러로 죽었으면 `Err({kind: 'error, code, message, at})`([`supervise`](#fn-supervise)와 같은 맵). `scope` 안에서는 그 전에 태스크 범위가 실패하므로, 이 경우는 주로 `supervise`에서 본다.
- 취소됐으면 `Err({kind: 'cancelled})`.

이미 끝난 태스크면 곧바로 돌려주고, 여러 번 불러도 같은 결과다. 기다리는 시간에 한도를 두려면 [`timeout`](#fn-timeout)으로 감싼다. 시간이 지나도 태스크 자체는 계속 돈다(멈추려면 `cancel`).

**함수가 돌려준 `Err`는 읽어야 한다.** 읽기 전에 읽을 수 없게 되면 실패다(E0607, 위치는 `spawn` 자리). 태스크가 끝날 때 핸들이 하나도 없을 때, 끝난 뒤 마지막 핸들이 읽히지 않은 채 사라질 때, 범위가 닫힐 때 핸들이 범위 밖에 남았을 때가 그렇다. `scope`는 실패하고 `supervise`는 `on_fail`이 `code: "E0607"`로 받는다. 리스트·맵·튜플·태그를 돌려주면 그 안도 깊이와 상관없이 본다(버려지는 `Err`와 같다). 태스크 자신이 취소되어 끝난 결과(`Err({kind: 'cancelled})`)는 세지 않는다. 함수가 돌려준 `Err`는 런타임이 만든 것(`timeout`의 `Err timeout`, `recv`의 `Err closed`)이라도 센다. 범위가 취소(`cancel(s)`, 바깥의 취소, 기한, `exit`)로 되감기는 동안 읽을 수 없게 된 `Err`도 세지 않는다: 취소는 그 결과를 더는 원하지 않는다는 뜻이다. 그래서 [`timeout`](#fn-timeout) 안에서 이미 `Err`로 끝난 태스크가 있어도 결과는 `Err timeout`이다. 다만 범위는 그대로이고 읽을 태스크만 [`cancel(t)`](#fn-cancel)로 끊었으면 그 `Err`는 정말 버려진 것이라 E0607이다. 그러니 `Err`가 날 수 있는 결과는 범위 안에서 `await`한다.

#### 매개변수

- `t`: 태스크 핸들.

#### 돌려주는 값

`Ok(태스크 함수의 값)`, 또는 위의 `Err`.

#### 에러

`t`가 태스크가 아니면 런타임 에러 E0403.

#### 예제

**결과 받기**

```fung run
print(scope(s => await(spawn(s, () => 6 * 7))!)!)
```

**읽지 않은 `Err`**

```fung run exit=1 error=E0607
scope(fn(s):
  spawn(s, () => parse_int("x"))
;;)
print("not reached")
```

**기다리는 시간에 한도 두기**

```fung run
r = scope(fn(s):
  t = spawn(s, fn():
    sleep(1s)
    "late"
  ;;)
  r = timeout(() => await(t), 20ms)
  cancel(t)
  r
;;)!
print(r)
```

`timeout`이 기다림만 끊으므로 태스크는 `cancel`로 따로 멈춘다. 그러지 않으면 태스크 범위가 1초 동안 그 태스크를 기다린다.

**취소된 태스크**

```fung run
print(scope(fn(s):
  t = spawn(s, fn():
    sleep(1s)
    "late"
  ;;)
  cancel(t)
  await(t)
;;)!)
```

#### 같이 보기

[`spawn`](#fn-spawn), [`timeout`](#fn-timeout), [`cancel`](#fn-cancel)

:::

:::fn timeout(f: fn, d: dur)

`f()`를 불러 `Ok(f()의 값)`을 돌려주되, `d`가 지나면 `f` 안의 모든 것을 취소하고 `Err({kind: 'timeout})`을 돌려준다.

#### 설명

`d` 안에 끝나면 `f()`의 결과를 `Ok`로 감싸 돌려준다. `f`가 돌려준 `Err`는 `Ok(Err(e))`라 시간 초과와 구별된다: `timeout(() => http.get(url), 2s)!?`는 시간 초과에서 멈추고 요청의 실패는 호출자에게 넘긴다. 기한이 지나면 `f` 안에서 돌던 모든 것, 곧 그 안에서 연 태스크 범위의 태스크까지 취소하고 `Err({kind: 'timeout})`을 돌려준다. 취소되는 동안에도 [`with`](program.html#fn-with)의 `release`는 끝까지 돈다. `d`가 `0s`면 `f`를 부르지 않고 곧바로 `Err({kind: 'timeout})`이다. 음수 기간은 E0403이다(남은 시간을 계산해 음수가 될 수 있으면 `max([d, 0s])`로 드러낸다).

기한이 겹치면 이른 기한이 이긴다. 바깥 기한이 먼저 지나면 바깥 `timeout`이 답한다.

**무엇이 끊기나**: `sleep`, 채널 연산, 소켓은 곧바로 끊긴다. 외부 명령(`exec`·`sh`)은 SIGTERM으로 끝낸다(2초 뒤 SIGKILL). 경로만 읽는 파일 함수(`fs.read`·`read_lines`·`list`·`glob`·`walk`·`exists`·`stat`)와 정규식 컴파일도 곧바로 끊긴다. 다만 운영체제 스레드는 멈출 수 없어서 그 읽기는 뒤에서 끝까지 돈다. 장치(`/dev/tty` 등)를 읽던 것이면 나중에 온 바이트를 그 읽기가 가져가 버린다. FIFO는 다르다: 이벤트 루프에서 기다리므로 읽기·쓰기 모두 곧바로 끊기고 바이트를 잃지 않는다. FIFO 핸들이나 표준 입력의 `read_lines`가 끊기면 그때까지 읽은 줄은 다음 읽기가 먼저 받는다. 받는 끝에서 값을 모으는 호출(`take(rx, n)`, `map(rx, f)`, `sort(rx)`, `zip` 등)이 끊기면 그때까지 받은 값은 채널로 돌아가지 않고 사라진다. 무엇을 바꾸는 파일 함수(쓰기, 지우기, 옮기기)와 정규 파일의 핸들 읽기·쓰기(`read_line(f)` 등)는 이미 시작했으면 끝날 때까지 끊기지 않고, 끝나는 즉시 끊긴다. 그 일의 결과는 버린다(연 핸들은 닫는다). 취소된 쓰기가 나중에 몰래 일어나지 않게 하려는 것이다([런타임](../../vm/internals.html#concurrency)).

#### 매개변수

- `f`: 인자 없는 함수.
- `d`: 기간.

#### 돌려주는 값

`Ok(f()의 결과)`, 또는 `Err({kind: 'timeout})`.

#### 에러

`f`가 함수가 아니거나 `d`가 기간이 아니거나 음수면 런타임 에러 E0403. `f` 안의 런타임 에러는 그대로 난다. 효과 없는 함수만 넘긴 호출은 결과를 계산할 뿐이라, 문장으로 쓰면 컴파일 에러 E0234다([블록](../language/blocks.html)): `timeout(() => slow(n), 50ms)`는 `r = timeout(…)`으로 받거나 `!`로 푼다.

#### 예제

**제때 끝날 때와 아닐 때**

```fung run
print(timeout(() => 1 + 1, 1s))
(_tx, rx) = channel()
print(timeout(() => recv(rx), 10ms))
```

**걸린 명령 끊기**

```fung run
r = timeout(() => exec(["sleep", "10"]), 100ms)
print(r ~! "gave up")
```

**안의 태스크 범위까지 취소된다**

```fung run
r = timeout(fn():
  scope(fn(s):
    spawn(s, fn():
      sleep(5s)
      print("never printed")
    ;;)
    "body"
  ;;)
;;, 20ms)
print(r)
```

**서버마다 기한 두기**

```fung run
fn probe(host) = timeout(fn():
  sleep(host == "slow-1" then 1s else 10ms)
  "${host} up"
;;, 500ms)

print(scope(s => map(["web-1", "slow-1"], h => spawn(s, () => probe(h))) |> map(t => await(t)!))!)
```

#### 같이 보기

[`cancel`](#fn-cancel), [`await`](#fn-await), [`exec`](process.html#fn-exec), [`with`](program.html#fn-with), [`parse_dur`](convert.html#fn-parse_dur)

:::

:::fn cancel(t: task | scope)

태스크나 태스크 범위를 취소한다. 그 아래의 태스크에도 전파된다.

#### 설명

취소는 "지금 멈춰라"다. 취소된 태스크는 다음 호출(내장 함수 호출 포함)이나 지금 기다리고 있는 자리에서 멈추고, 지나는 [`with`](program.html#fn-with)의 `release`를 돌린 뒤 끝난다. 그 태스크를 `await`하면 `Err({kind: 'cancelled})`다. 태스크 범위를 취소하면 본문과 그 안의 모든 태스크가 취소되고 `scope`는 `Err({kind: 'cancelled})`를 돌려준다.

취소는 실패가 아니라 종료 코드에 영향이 없다. 이미 끝난 태스크를 취소하면 아무 일도 없다(`await`는 원래 결과를 준다). 닫힌 태스크 범위(`scope(`가 이미 돌아온 범위)는 취소할 것이 없으므로, 그 핸들로 부르면 `spawn`처럼 E0706이다. "하던 일을 마치고 끝내라"는 정중한 요청은 [`stop_signal`](#fn-stop_signal)의 몫이다.

#### 매개변수

- `t`: 태스크 핸들 또는 태스크 범위 핸들.

#### 돌려주는 값

`nil`.

#### 에러

`t`가 태스크도 태스크 범위도 아니면 런타임 에러 E0403. 닫힌 태스크 범위면 런타임 에러 E0706(`` `cancel` on a closed scope ``).

#### 예제

**먼저 끝난 쪽만 쓰기**

```fung run
winner = scope(fn(s):
  (tx, rx) = channel(2)
  a = spawn(s, fn():
    sleep(10ms)
    send(tx, "mirror-a")!
  ;;)
  b = spawn(s, fn():
    sleep(1s)
    send(tx, "mirror-b")!
  ;;)
  got = recv(rx)!
  cancel(a)
  cancel(b)
  got
;;)!
print(winner)
```

**태스크 범위 취소**

```fung run
r = scope(fn(s):
  spawn(s, fn():
    sleep(1s)
    print("never printed")
  ;;)
  cancel(s)
  "not returned"
;;)
print(r)
```

#### 같이 보기

[`timeout`](#fn-timeout), [`await`](#fn-await), [`stop_signal`](#fn-stop_signal)

:::

## 채널 {#channels}

:::fn channel(n: int = 0)

채널을 만들고 두 끝 `(tx, rx)`, 곧 보내는 끝과 받는 끝을 돌려준다.

#### 설명

**채널**은 태스크 사이로 값을 나르는 관이다. 보내는 끝 `tx`(`sender`)로 [`send`](#fn-send)한 값이 받는 끝 `rx`(`receiver`)의 [`recv`](#fn-recv)로 보낸 순서대로 나온다. 출력은 `<sender>`·`<receiver>`, `type_of`는 `'sender`·`'receiver`, 타입 표기도 `sender`·`receiver`다.

`n`은 버퍼 크기다. 0(기본)이면 받는 쪽이 받을 때까지 `send`가 기다린다(주고받기가 맞물린다). `n`이 있으면 버퍼가 찰 때까지는 기다리지 않는다. 생산자가 소비자보다 너무 앞서지 않게 하는 것이 버퍼 크기의 역할이다.

끝은 복사할 수 있다. 같은 `tx`를 여러 생산 태스크에, 같은 `rx`를 여러 일꾼 태스크에 줄 수 있다. 받는 끝은 `for`, `map`, `take` 같은 컬렉션 함수로 돌 수 있다. 값이 올 때마다 처리하고, 채널이 닫히면 끝난다.

**채널은 [`close`](#fn-close)로만 닫힌다.** 다 보낸 쪽이 `close(tx)`를 부르면 받는 쪽은 남은 값을 다 받은 뒤 `Err({kind: 'closed})`를 받고, 받는 끝을 돌던 `for`는 끝난다. 받는 쪽이 먼저 그만두면 `close(rx)`로 닫는다: 버퍼를 버리고, 그 뒤의 `send`는 `Err({kind: 'closed})`라 보내는 쪽도 멈출 수 있다. 끝의 사본이 사라지는 것(변수가 값을 놓는 것, 태스크가 끝나는 것)은 채널에 아무 일도 하지 않는다.

모든 태스크가 서로를 기다려 아무도 나아갈 수 없으면 **교착**(deadlock)이고 런타임 에러 E0702다. 닫는 것을 잊고 받거나 닫히기를([`wait_closed`](#fn-wait_closed)) 기다리면 이렇게 끝난다. 도움말이 `close`를 알려 주고, 기다리는 쪽이 보내는 끝을 쥐고 있으면 그 이름도 알려 준다.

#### 매개변수

- `n`: 버퍼 크기(정수). 기본은 0.

#### 돌려주는 값

튜플 `(sender, receiver)`.

#### 에러

`n`이 0 이상의 정수가 아니면 런타임 에러 E0403.

#### 예제

**생산자 태스크가 다 보내고 닫기**

```fung run
fn numbers(s, n):
  (tx, rx) = channel()
  spawn(s, fn():
    each(0..n, i => send(tx, i))
    close(tx)!
  ;;)
  rx
;;

scope(fn(s):
  for x in numbers(s, 3):
    print(x)
  ;;
  nil
;;)
```

생산 태스크가 마지막 값을 보낸 뒤 채널을 닫으므로 `for`가 끝난다. `for`는 값이 없는 문장이라, `for`로 일을 마치는 함수는 `nil`로 맺는다.

**일꾼 여럿이 한 채널에서 받기**

```fung run
out = scope(fn(s):
  (jobs_tx, jobs) = channel()
  (res_tx, results) = channel()
  for _ in 1..=2:
    spawn(s, fn():
      for j in jobs:
        send(res_tx, j * j)!
      ;;
      nil
    ;;)
  ;;
  spawn(s, fn():
    each(1..=4, j => send(jobs_tx, j))
    close(jobs_tx)!
  ;;)
  results |> take(4) |> sort
;;)!
print(out)
```

결과가 오는 순서는 일꾼에 따라 다를 수 있으므로 정렬해서 본다. 일감 채널을 닫아야 일꾼의 `for`가 끝나고 태스크 범위가 돌아온다.

**닫지 않은 채널에서 받으면 교착**

```fung run exit=1 error=E0702
(_tx, rx) = channel()
for x in rx:
  print(x)
;;
```

아무도 `close`를 부르지 않으므로 채널은 닫히지 않는다. 에러의 도움말이 `close(_tx)`를 짚어 준다.

#### 같이 보기

[`send`](#fn-send), [`recv`](#fn-recv), [`close`](#fn-close), [`conc.fan_in`](../modules/conc.html#fn-conc-fan_in), [컬렉션](collections.html)

:::

:::fn send(tx: sender, x)

보내는 끝 `tx`로 값 `x`를 보낸다. `Ok(nil)`, 닫혔으면 `Err({kind: 'closed})`.

#### 설명

버퍼가 없거나 찼으면 받는 쪽이 받아 갈 때까지 기다린다. 기다리는 보내는 쪽이 여럿이면 먼저 기다린 쪽의 값이 먼저 간다. 채널이 닫혔으면(어느 끝으로든) `Err({kind: 'closed})`를 돌려준다. 결과값이므로 문장으로 쓴 `send(tx, v)`가 닫힌 채널을 만나면 E0606으로 멈춘다. 받는 쪽이 먼저 그만둘 수 있으면 `match`로 가르거나, 그만둬도 되면 `_ = send(tx, v)`로 쓴다.

값은 불변이므로 복사 걱정 없이 무엇이든 보낸다. 다른 채널의 끝(응답을 받을 채널)도 보낼 수 있다. 다만 채널에 **그 채널 자신의** 끝을 보내면(어느 끝이든, `x` 안 어디에 들어 있어도) 런타임 에러 E0709다. fung은 메모리를 참조 계수로 회수하므로 자기 끝을 담은 채널은 해제되지 않기 때문이다. 다른 채널의 버퍼나 끝난 태스크의 결과를 거쳐 자기 끝에 닿는 값(서로의 받는 끝을 담은 두 채널)도 같은 이유로 E0709다. 채널 끝 같은 바뀌는 것을 품지 않은 값은 이 검사를 위해 훑지 않으므로 큰 값을 보내도 느리지 않다.

#### 매개변수

- `tx`: 보내는 끝.
- `x`: 보낼 값.

#### 돌려주는 값

`Ok(nil)` 또는 `Err({kind: 'closed})`.

#### 에러

- `tx`가 보내는 끝이 아니면(받는 끝이면) 런타임 에러 E0403.
- 채널에 자기 끝을 보내거나, 다른 채널·태스크를 거쳐 자기 끝에 닿는 값을 보내면 E0709.
- 아무도 받지 않는데 기다리기만 하면 E0702(교착).

#### 예제

**버퍼와 닫힌 채널**

```fung run
(tx, _rx) = channel(2)
print(send(tx, 1), send(tx, 2))
print(timeout(() => send(tx, 3), 10ms))
close(tx)
print(send(tx, 4))
```

버퍼 2개가 차자 세 번째 `send`는 기다리다 기한에 끊긴다.

**응답 채널을 함께 보내기**

```fung run
scope(fn(s):
  (req_tx, reqs) = channel()
  spawn(s, fn():
    for (n, reply) in reqs:
      send(reply, n * 2)!
    ;;
    nil
  ;;)
  (reply_tx, reply_rx) = channel(1)
  send(req_tx, (21, reply_tx))!
  print(recv(reply_rx)!)
  close(req_tx)!
;;)
```

**받는 쪽이 먼저 그만둘 때**

```fung run
scope(fn(s):
  (tx, rx) = channel()
  spawn(s, fn():
    print("got", recv(rx)!)
    close(rx)!
  ;;)
  send(tx, "a")!
  r = match send(tx, "b"):
    Ok(_)                     => "sent"
    Err({kind: 'closed, ...}) => "receiver gone"
  ;;
  print(r)
;;)
```

받는 태스크가 하나만 받고 `close(rx)`로 받는 쪽을 닫았으므로, 두 번째 `send`는 기다리다 `Err({kind: 'closed})`를 받는다.

#### 같이 보기

[`recv`](#fn-recv), [`channel`](#fn-channel), [`close`](#fn-close)

:::

:::fn recv(rx: receiver)

받는 끝 `rx`에서 값 하나를 받는다. `Ok(v)`, 닫혔고 남은 값이 없으면 `Err({kind: 'closed})`.

#### 설명

값이 올 때까지 기다린다. 받는 쪽이 여럿이면 먼저 기다리기 시작한 쪽이 먼저 받는다. 채널이 닫혀도 버퍼에 남은 값은 먼저 다 준 뒤에 `Err({kind: 'closed})`를 준다. 그래서 닫힘은 "더 올 것이 없다"는 정상적인 끝이다. 받는 끝을 끝까지 돌 때는 `recv`를 되풀이하는 대신 `for x in rx:`를 쓴다.

기다리는 시간은 [`timeout`](#fn-timeout)으로 정한다: `timeout(() => recv(rx), 1s)`. 기한이 지나면 받지 않은 값은 채널에 그대로 남는다.

#### 매개변수

- `rx`: 받는 끝.

#### 돌려주는 값

`Ok(값)` 또는 `Err({kind: 'closed})`.

#### 에러

- `rx`가 받는 끝이 아니면 런타임 에러 E0403.
- 보낼 수 있는 태스크가 없는데 기다리면 E0702(교착).

#### 예제

**받기**

```fung run
(tx, rx) = channel(1)
send(tx, "hi")!
print(recv(rx)!)
```

**닫혀도 남은 값은 받는다**

```fung run
(tx, rx) = channel(3)
send(tx, 1)!
send(tx, 2)!
close(tx)
print(recv(rx), recv(rx), recv(rx))
```

**기한을 두고 받기**

```fung run
(tx, rx) = channel()
print(timeout(() => recv(rx), 10ms) ~! "nothing yet")
close(tx)
```

#### 같이 보기

[`send`](#fn-send), [`recv_now`](#fn-recv_now), [`timeout`](#fn-timeout), [for](../language/for.html)

:::

:::fn recv_now(rx: receiver)

기다리지 않고 받는 끝 `rx`를 한 번 본다. 받을 값이 있으면 `Ok(v)`, 없으면 `Err({kind: 'empty})`, 닫혔고 남은 값이 없으면 `Err({kind: 'closed})`.

#### 설명

[`recv`](#fn-recv)가 기다릴 자리에서 기다리는 대신 `Err({kind: 'empty, message: "channel empty"})`를 돌려준다. 받는 것은 `recv`와 같다: 버퍼의 맨 앞 값, 버퍼가 없는 채널(`channel()`)이면 이미 기다리고 있는 보내는 쪽의 값. 그래서 버퍼 없는 채널에서는 보내는 쪽이 먼저 `send`로 기다리고 있을 때만 받는다.

일꾼이 다른 일 사이에 "쌓인 일이 있나", "정지 요청이 왔나"를 볼 때 쓴다(정지 신호면 `Err({kind: 'closed})`가 요청이 온 것이다). 값을 기다릴 때는 `recv`를 쓴다. `recv_now`를 `sleep` 없이 되풀이하면 기다리는 대신 차례만 먹는다.

#### 매개변수

- `rx`: 받는 끝.

#### 돌려주는 값

`Ok(값)`, `Err({kind: 'empty})` 또는 `Err({kind: 'closed})`.

#### 에러

`rx`가 받는 끝이 아니면 런타임 에러 E0403.

#### 예제

**쌓인 일을 기다리지 않고 꺼내기**

```fung run
(tx, rx) = channel(2)
send(tx, "job-1")!
for _ in 1..=2:
  match recv_now(rx):
    Ok(job)                  => print("doing", job)
    Err({kind: 'empty, ...}) => print("nothing queued")
    Err(_)                   => print("closed")
  ;;
;;
```

**정지 요청이 왔는지 보기**

```fung run
stop = stop_signal()
print(recv_now(stop))
request_stop()
print(recv_now(stop))
```

#### 같이 보기

[`recv`](#fn-recv), [`send_now`](#fn-send_now), [`wait_closed`](#fn-wait_closed)

:::

:::fn send_now(tx: sender, x)

기다리지 않고 보내는 끝 `tx`로 `x`를 보낸다. 넘겼으면 `Ok(nil)`, 기다려야 하면 `Err({kind: 'full})`, 닫혔으면 `Err({kind: 'closed})`.

#### 설명

[`send`](#fn-send)가 기다릴 자리에서 기다리는 대신 `Err({kind: 'full, message: "channel full"})`를 돌려준다. 값은 기다리는 받는 쪽에게 바로 가거나 버퍼의 빈자리에 들어간다. 버퍼 없는 채널이면 받는 쪽이 이미 `recv`로 기다리고 있을 때만 보낸다.

받는 쪽이 따라오지 못할 때 기다리지 않고 버리는 일(로그·지표 전송의 역압)에 쓴다. 자기 채널의 끝을 담은 값은 `send`처럼 E0709다.

#### 매개변수

- `tx`: 보내는 끝.
- `x`: 보낼 값.

#### 돌려주는 값

`Ok(nil)`, `Err({kind: 'full})` 또는 `Err({kind: 'closed})`.

#### 에러

- `tx`가 보내는 끝이 아니면 런타임 에러 E0403.
- `x`가 같은 채널의 끝을 담고 있거나 다른 채널·태스크를 거쳐 닿으면 E0709.

#### 예제

**가득 차면 버리기**

```fung run
(tx, rx) = channel(2)
dropped = fold(1..=5, 0, (n, i) => is_ok(send_now(tx, "line ${i}")) then n else n + 1)
close(tx)
print(map(rx, x => x), "dropped:", dropped)
```

#### 같이 보기

[`send`](#fn-send), [`recv_now`](#fn-recv_now)

:::

:::fn wait_closed(rx: receiver)

받는 끝 `rx`의 채널이 닫힐 때까지 기다린다. 값은 꺼내지 않는다.

#### 설명

닫히면 `nil`을 돌려준다. 이미 닫혔으면 곧바로 돌아온다. 버퍼에 남은 값은 그대로 남아서 뒤에 [`recv`](#fn-recv)나 `for`로 받을 수 있다. 채널은 [`close`](#fn-close)로만 닫힌다.

정지 신호를 기다릴 때 쓴다: `wait_closed(stop)`. 정지 요청은 정지 채널을 닫아서 알리기 때문이다. `recv(stop)`도 기다리지만 닫힘을 `Err({kind: 'closed})`로 돌려주므로 문장으로 쓰면 버려진 `Err`(E0606)가 된다. 생산자가 다 보내고 채널을 닫기를 값을 꺼내지 않고 기다릴 때도 쓴다.

기다리는 동안 `rx`를 쥐고 있으므로, 정지 신호에서 기다리는 것은 "보는 쪽"이다([`stop_signal`](#fn-stop_signal)). 기한은 [`timeout`](#fn-timeout)으로 둔다. 아무도 `close`를 부르지 않고 다른 태스크도 모두 기다리면 교착(E0702)이고, 기다리는 태스크가 그 채널의 보내는 끝을 쥐고 있으면 보고가 그 끝을 짚어 준다([`channel`](#fn-channel)).

#### 매개변수

- `rx`: 받는 끝.

#### 돌려주는 값

`nil`.

#### 에러

- `rx`가 받는 끝이 아니면 런타임 에러 E0403.
- 닫을 수 있는 태스크가 없는데 기다리면 E0702(교착). 정지 신호만 기다리는 것은 교착이 아니다(신호가 깨운다).

#### 예제

**생산자가 끝나기를 기다린 뒤 모아 받기**

```fung run
(tx, rx) = channel(3)
scope(fn(s):
  spawn(s, fn():
    each(["a", "b", "c"], x => send(tx, x)!)
    close(tx)
  ;;)
  wait_closed(rx)
;;)
print(map(rx, x => x))
```

**정지 요청까지 기다리기**

```fung run
stop = stop_signal()
scope(fn(s):
  spawn(s, fn():
    wait_closed(stop)
    print("worker: stopping")
  ;;)
  request_stop()
;;)
```

#### 같이 보기

[`stop_signal`](#fn-stop_signal), [`recv`](#fn-recv), [`recv_now`](#fn-recv_now)

:::

:::fn close(x: sender | receiver | file)

채널(어느 끝으로든)이나 파일 핸들을 지금 닫는다.

#### 설명

닫을 수 있는 것은 이 함수 하나로 닫는다.

- **채널**: 채널은 `close`로만 닫힌다(끝의 사본이 사라지는 것은 채널에 아무 일도 하지 않는다). 그 끝의 다른 사본이 살아 있어도 지금 닫는다.
  - **보내는 끝** `close(tx)`: 다 보냈다는 뜻이다. 받는 쪽은 남은 값을 받은 뒤 `Err({kind: 'closed})`를 받고, 그 뒤의 `send`는 `Err({kind: 'closed})`다.
  - **받는 끝** `close(rx)`: 받기를 그만둔다는 뜻이다. 버퍼에 남은 값은 버리고, 기다리던 `send`와 그 뒤의 `send`는 `Err({kind: 'closed})`라 보내는 쪽도 멈출 수 있다.
  - 이미 닫힌 채널(어느 끝, 어느 사본으로 닫았든)을 다시 닫으면 파일 핸들처럼 `Err({kind: 'closed})`다: 두 번 닫기는 대개 실수이고, 버리면 E0606으로 드러난다. 닫혔을 수 있는 채널을 그래도 닫으려면 `_ = close(tx)`로 쓴다.
- **파일 핸들**([`fs.open`](../modules/fs.html#fn-fs-open)): 버퍼에 남은 쓰기를 디스크에 비우고 핸들을 닫는다. 비우기나 닫기가 실패하면 그 에러를 돌려준다(NFS처럼 닫을 때에야 쓰기를 보내는 파일 시스템에서는 디스크 가득 참이 여기서 나온다). 닫힌 핸들로 읽고 쓰면 `Err({kind: 'closed})`이고, 한 번 더 닫아도 같다. 닫지 않은 핸들은 그 값의 마지막 사본이 사라지면 런타임의 닫기 스레드가 비우고 닫는다. 그래서 데이터가 파일에 닿는 때는 정해져 있지 않고, 그 비우기나 닫기가 실패하면 표준 에러에 [E0810](../errors.html#E0810)을 쓰고 종료 코드가 1이 된다. 그래서 쓴 핸들은 직접 닫거나 [`fs.with_open`](../modules/fs.html#fn-fs-with_open)을 쓴다.

#### 매개변수

- `x`: 채널의 끝(보내는 끝이나 받는 끝), 또는 파일 핸들.

#### 돌려주는 값

`Ok(nil)`, 또는 아래의 `Err`.

#### 에러

- `x`가 채널의 끝도 파일 핸들도 아니면 런타임 에러 E0403.
- 이미 닫혔으면 `Err({kind: 'closed})`(채널, 파일 핸들 모두).
- 파일 핸들: `Err({kind: 'io})`(버퍼를 비우다 실패, 디스크가 참 등).

#### 예제

**최상위 채널을 닫고 끝까지 받기**

```fung run
(tx, rx) = channel(3)
each(["a", "b", "c"], x => send(tx, x))
close(tx)
for x in rx:
  print(x)
;;
```

**파일 핸들 닫기**

```fung run
import fs

h = fs.open("out.txt", 'write)!
fs.write_line(h, "one")!
print(close(h))
print(close(h))
print(fs.write_line(h, "two"))
```

**받는 쪽이 먼저 그만두기**

```fung run
(tx, rx) = channel(2)
send(tx, 1)!
print(recv(rx)!)
close(rx)!
print(send(tx, 2))
```

#### 같이 보기

[`channel`](#fn-channel), [`send`](#fn-send), [`fs.open`](../modules/fs.html#fn-fs-open), [`fs.with_open`](../modules/fs.html#fn-fs-with_open)

:::

## 정지 요청 {#stop}

:::fn stop_signal()

정지 요청을 받는 끝(`receiver`)을 돌려준다. 정지 요청이 오면 이 끝이 닫힌다.

#### 설명

정지 요청은 "하던 일을 마치고 끝내라"이다. 첫 SIGINT·SIGTERM(터미널의 Ctrl-C, `kill`, 컨테이너 종료)이나 [`request_stop`](#fn-request_stop)이 보낸다. 요청이 오면 이 끝이 닫히므로 `recv`는 `Err({kind: 'closed})`를 돌려주고, 이 끝을 도는 `for`는 끝난다. 그때까지 이 끝으로 오는 값은 없다. 기다리기만 할 때는 [`wait_closed(stop)`](#fn-wait_closed), 기다리지 않고 요청이 왔는지 볼 때는 [`recv_now(stop)`](#fn-recv_now)이 `Err({kind: 'closed})`인지 본다(문장으로 쓴 `recv(stop)`은 닫힘의 `Err`를 버리므로 E0606이다). 이것은 [취소](#fn-cancel)("지금 멈춰라")와 다르다. 받은 쪽이 스스로 정리하고 끝낸다.

이 끝의 사본이 하나라도 살아 있으면 "보는 쪽이 있다". 보는 쪽이 있으면 정지 요청은 이 끝을 닫기만 하고, 프로그램은 진입 파일이 끝날 때 끝난다(종료 코드 0). 신호가 왔을 때 이 끝에서 기다리는 태스크가 없으면(끝을 쥐고만 있으면) 표준 에러에 `note: stop requested; press again to end now`를 쓴다. 판정은 같아서 프로그램은 이어 돌고, 곧바로 끝내려면 한 번 더 누른다. 보는 쪽이 없으면 정지 요청은 프로그램을 취소한다(`with`의 해제는 돈다, 종료 코드 130·143). 그래서 정지 요청을 모르는 스크립트의 Ctrl-C는 바로 멈춘다. 두 번째 신호는 해제를 기다리지 않고 곧바로 끝낸다(128 + 신호 번호). 이 끝에서만 기다리는 것은 교착이 아니다(신호가 깨운다). 정지 요청이 이미 왔으면 닫힌 끝을 준다.

[`http.serve`](../modules/http.html)는 이것으로 새 연결을 그만 받고 처리 중인 요청을 마무리한다.

#### 매개변수

없다.

#### 돌려주는 값

받는 끝.

#### 에러

없다.

#### 예제

**요청을 받고 하던 일을 마치기**

```fung run
stop = stop_signal()
request_stop()
print(recv(stop))
print("cleaning up, then exiting normally")
```

**일꾼이 정지 요청까지 돌기**

```fung run
stop = stop_signal()
scope(fn(s):
  spawn(s, fn():
    wait_closed(stop)
    print("worker: finished current job, stopping")
  ;;)
  spawn(s, fn():
    sleep(10ms)
    request_stop()
  ;;)
;;)
print("done")
```

실제 서비스에서는 두 번째 태스크 대신 Ctrl-C나 `kill`이 요청을 보낸다.

#### 같이 보기

[`request_stop`](#fn-request_stop), [`cancel`](#fn-cancel), [`with`](program.html#fn-with), [`http.serve`](../modules/http.html)

:::

:::fn request_stop()

코드에서 정지 요청을 보낸다. 첫 신호(SIGINT·SIGTERM)와 똑같이 동작한다.

#### 설명

보는 쪽([`stop_signal`](#fn-stop_signal)의 끝)이 있으면 그 끝들을 닫고 `nil`을 돌려준다. 보는 쪽이 없으면 `exit(0)`처럼 프로그램을 끝낸다. 관리용 요청이나 헬스체크 실패로 스스로 내려가는 서비스, 정상 종료를 시험하는 `fung test`에 쓴다. `fung test`는 테스트 블록마다 정지 상태를 새로 둔다. REPL에서도 같다. 보는 쪽이 없으면 `exit(0)`처럼 세션을 끝낸다.

#### 매개변수

없다.

#### 돌려주는 값

`nil`(보는 쪽이 있을 때). 없으면 돌아오지 않는다.

#### 에러

없다.

#### 예제

**보는 쪽이 있을 때**

```fung run
stop = stop_signal()
print(request_stop())
print(recv(stop))
```

**보는 쪽이 없으면 프로그램이 끝난다**

```fung run
print("before")
request_stop()
print("not reached")
```

#### 같이 보기

[`stop_signal`](#fn-stop_signal), [`exit`](program.html#fn-exit)

:::

## 나누는 상태 {#atoms}

:::fn atom(x)

값 `x`를 담은 칸(`atom`)을 만든다. 태스크 사이에 나누는 바뀌는 상태는 이것으로 둔다.

#### 설명

fung의 값은 불변이고 이름은 다시 대입할 수 없으므로, 여러 태스크가 함께 보는 카운터나 캐시 같은 **바뀌는 상태**는 `atom`에 둔다. 칸 자체는 그대로이고 안의 값을 [`swap`](#fn-swap)·[`reset`](#fn-reset)으로 바꾸며, [`deref`](#fn-deref)로 읽는다. 출력은 `<atom>`(값을 보이지 않는다), `type_of`는 `'atom`, 타입 표기는 `a: atom`, `==`는 같은 칸인지를 본다(같은 값을 담은 다른 칸은 다르다).

안에는 바뀌는 것(atom, 채널 끝, 태스크·태스크 범위 핸들, 파일, 소켓, 그리고 그것들을 품은 리스트·맵·튜플·태그·클로저)을 넣지 못한다(E0708). 상태는 평범한 불변 값이어야 하기 때문이다. 이 검사는 값이 커도 빠르다.

먼저 다른 방법을 생각한다. 태스크의 결과는 `await`로 모으고, 흐름은 채널로 나르는 것이 대개 더 단순하다. `atom`은 정말로 여러 태스크가 같은 상태를 봐야 할 때 쓴다.

#### 매개변수

- `x`: 처음 값. 바뀌는 것을 품지 않은 값.

#### 돌려주는 값

atom.

#### 에러

`x`가 바뀌는 것을 품고 있으면 런타임 에러 E0708.

#### 예제

**만들고 읽기**

```fung run
a = atom(0)
print(a, type_of(a), deref(a), a == a, atom(0) == atom(0))
```

**여러 태스크가 함께 세기**

```fung run
hits = atom(0)
scope(s => each(1..=100, _ => spawn(s, () => swap(hits, n => n + 1))))
print(deref(hits))
```

**바뀌는 것은 넣지 못한다**

```fung run exit=1 error=E0708
(tx, _rx) = channel()
_registry = atom({main: tx})
```

#### 같이 보기

[`swap`](#fn-swap), [`reset`](#fn-reset), [`deref`](#fn-deref), [`channel`](#fn-channel)

:::

:::fn swap(a: atom, f: fn)

`f(지금 값)`으로 atom의 값을 바꾸고 새 값을 돌려준다. 여러 태스크가 동시에 바꿔도 갱신이 사라지지 않는다.

#### 설명

**비교 후 교체**(compare-and-swap)로 동작한다. 지금 값을 읽어 `f`로 새 값을 계산하고, 그사이 아무도 바꾸지 않았으면 바꾼다. 누가 먼저 바꿨으면 그 새 값으로 `f`를 다시 돌린다. 그래서 `deref`로 읽고 `reset`으로 쓰는 두 단계 사이에 다른 태스크가 끼어들어 갱신이 사라지는 일이 없다.

`f`는 여러 번 돌 수 있으므로 **순수 계산만** 한다. 출력, 표준 입력, `exit`, 태스크·채널 연산, `sleep`, 정지 요청(`stop_signal`·`request_stop`), 다른 atom의 `swap`·`reset`, 파일·네트워크·외부 프로세스를 부르면 런타임 에러 E0707이다. 에러는 부른 함수의 이름을 댄다(`fs.with_open`, `http.get`, `print` 등). 읽기(`deref`, 시간, 환경 변수)는 된다. `f`가 실패하면 상태는 그대로다.

#### 매개변수

- `a`: atom.
- `f`: 지금 값을 받아 새 값을 돌려주는 순수 함수.

#### 돌려주는 값

새 값.

#### 에러

- `f` 안의 부수효과는 런타임 에러 E0707.
- 새 값이 바뀌는 것을 품으면 E0708.

#### 예제

**세기**

```fung run
hits = atom(0)
each(1..=3, _ => swap(hits, n => n + 1))
print(deref(hits))
```

**맵 상태 갱신하기**

```fung run
stats = atom({ok: 0, failed: 0})
for code in [200, 500, 200]:
  key = code < 400 then "ok" else "failed"
  swap(stats, m => put(m, key, m[key] + 1))
;;
print(deref(stats))
```

**f 안에서 출력하면 에러**

```fung run exit=1 error=E0707
a = atom(0)
swap(a, fn(n):
  print("updating")
  n + 1
;;)
```

#### 같이 보기

[`reset`](#fn-reset), [`deref`](#fn-deref), [`atom`](#fn-atom)

:::

:::fn reset(a: atom, x)

atom의 값을 `x`로 바꾸고 `x`를 돌려준다.

#### 설명

지금 값과 상관없이 덮어쓴다. 지금 값을 바탕으로 바꾸는 일은 [`swap`](#fn-swap)으로 한다(`reset(a, deref(a) + 1)`은 그사이 다른 태스크의 갱신을 잃을 수 있다). 입출력이 필요한 갱신, 예를 들어 주기적으로 설정 파일을 다시 읽는 일은 갱신 태스크 하나가 읽어서 `reset`하고 나머지는 `deref`하는 모양으로 쓴다.

#### 매개변수

- `a`: atom.
- `x`: 새 값. 바뀌는 것을 품지 않은 값.

#### 돌려주는 값

`x`.

#### 에러

`x`가 바뀌는 것을 품으면 런타임 에러 E0708.

#### 예제

**덮어쓰기**

```fung run
cfg = atom({version: 1})
reset(cfg, {version: 2})
print(deref(cfg))
```

**갱신 태스크 하나, 읽는 쪽 여럿**

```fung run
current = atom("v1")
scope(fn(s):
  spawn(s, fn():
    sleep(10ms)
    reset(current, "v2")
  ;;)
  print("before:", deref(current))
  sleep(300ms)
  print("after:", deref(current))
;;)
```

#### 같이 보기

[`swap`](#fn-swap), [`deref`](#fn-deref)

:::

:::fn deref(a: atom)

atom의 지금 값을 돌려준다. 기다리지 않는다.

#### 설명

읽는 순간의 값이다. 돌려받은 값은 불변이라 그 뒤에 다른 태스크가 atom을 바꿔도 이미 받은 값은 바뀌지 않는다.

#### 매개변수

- `a`: atom.

#### 돌려주는 값

지금 값.

#### 에러

`a`가 atom이 아니면 런타임 에러 E0403.

#### 예제

**읽은 값은 바뀌지 않는다**

```fung run
a = atom([1, 2])
before = deref(a)
swap(a, xs => xs + [3])
print(before, deref(a))
```

#### 같이 보기

[`atom`](#fn-atom), [`swap`](#fn-swap)

:::

## 기다리기 {#sleep}

:::fn sleep(d: dur)

기간 `d`만큼 기다린다. 그동안 다른 태스크가 돈다.

#### 설명

지금 태스크만 세워 두고 다른 태스크는 계속 돈다. 취소되면(`timeout`, `cancel`, `exit`) 곧바로 깨어나 취소로 되감긴다. `d`가 `0s`면 기다리지 않고, 음수면 E0403이다(계산한 기간이면 `sleep(max([d, 0s]))`). 재시도 사이의 간격이나 주기적인 작업에 쓴다. 다른 태스크를 기다리는 데 `sleep`을 쓰지는 않는다. 그럴 때는 `await`나 채널로 기다려야 정확하다.

#### 매개변수

- `d`: 기간(`dur`). 수가 아니다(`sleep(1)`은 에러, `sleep(1s)`).

#### 돌려주는 값

`nil`.

#### 에러

`d`가 기간이 아니면 런타임 에러 E0403.

#### 예제

**잠깐 기다리기와 기한**

```fung run
print(sleep(10ms))
print(timeout(() => sleep(1s), 10ms))
```

**주기적으로 하기**

```fung run
fn poll(n):
  if n == 0: return "done" ;;
  print("poll", n)
  sleep(10ms)
  poll(n - 1)
;;

print(poll(3))
```

**수가 아니라 기간**

```fung run exit=2 error=E0403
sleep(1)
```

#### 같이 보기

[`timeout`](#fn-timeout), [`parse_dur`](convert.html#fn-parse_dur), [`conc.retry`](../modules/conc.html#fn-conc-retry)

:::
