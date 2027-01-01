---
lede: 값의 타입을 알아보고, 한 타입의 값을 다른 타입으로 바꾼다. <code>int</code>·<code>float</code>는 수 사이를, <code>str</code>·<code>sym</code>은 글과 이름 사이를 바꾸고 잘못된 입력에 런타임 에러를 낸다. 글에서 수를 읽는 것은 <code>parse_*</code>다.
description: fung prelude 타입과 변환: type_of, int, float, str, sym, sym_name, parse_int, parse_float, parse_dur.
---
# 타입과 변환

## 타입과 변환이란 {#types}

모든 값에는 **타입**(type)이 있다. `42`는 정수(`int`), `"42"`는 문자열(`str`), `'ok`는 심볼(`sym`)이다. 타입은 그 값으로 무엇을 할 수 있는지 정한다. 정수끼리는 더할 수 있지만 문자열 `"42"`에 1을 더할 수는 없다(`"42" + 1`은 에러 E0501이다). fung은 타입을 몰래 바꿔 주지 않는다. 바꾸려면 변환 함수를 직접 부른다. 타입 목록과 각 타입의 연산은 [값과 타입](../language/values.html)에 있다.

변환이 필요한 가장 흔한 경우는 **바깥에서 온 글자**다. 명령줄 인자, 환경 변수, 파일 내용, 외부 명령의 출력은 모두 문자열로 들어온다. 포트 번호 `"8080"`을 수로 쓰려면 정수로 바꿔야 한다.

변환 함수는 두 무리로 나뉜다.

- `int`·`float`·`str`·`sym`: 값의 꼴을 바꾼다. `int`·`float`는 수 사이(`int(3.9)`, `float(2)`)만, `str`은 어떤 값이든 글로, `sym`은 이름 모양의 글을 심볼로. 받는 타입은 다른 함수처럼 매개변수에 적혀 있어서, 타입이 틀리면 E0403이다(`int("8080")`, `sym(1)`). 타입은 맞는데 그 값을 바꿀 수 없으면(`int(1e30)`, `sym("a b")`) **런타임 에러**(E0513)로 프로그램을 멈춘다.
- `parse_int`·`parse_float`·`parse_dur`: 글에서 수와 기간을 **읽는다**. 글은 틀릴 수 있으므로 실패를 **값**으로 돌려준다(`Ok`/`Err`). 틀렸다면 코드가 틀린 자리면 `!`로 멈추고(`parse_int(s)!`), 사용자 입력처럼 틀릴 수 있으면 `?`·`~!`·`match`로 다룬다([결과값](results.html)).

## 함수 {#functions}

:::fn type_of(x)

값의 타입 이름을 심볼로 돌려준다.

#### 설명

돌려주는 심볼은 [값과 타입](../language/values.html) 표의 이름이다: `'int` `'float` `'str` `'bool` `'nil` `'sym` `'dur` `'time` `'list` `'map` `'tuple` `'range` `'fn` `'module` `'file` `'task` `'scope` `'sender` `'receiver` `'atom`. 내장 함수와 람다는 모두 `'fn`이다.

태그 값(`Ok(1)`, `Circle(3)`)은 태그 이름 자체가 타입이라 `Ok`, `Circle`이라는 심볼을 돌려준다(`type_of(Circle(3)) == Circle`). 결과값이면 `Ok`나 `Err`다(`type_of(Ok(1)) == Ok`). 결과값인지는 [`is_ok`](results.html#fn-is_ok)·`is_err`로도 가린다.

값의 모양에 따라 갈라지는 코드는 보통 `match`가 더 읽기 좋다. `type_of`는 에러 메시지에 타입을 보여 주거나, 여러 타입을 받는 함수의 입구에서 검사할 때 쓴다.

#### 매개변수

- `x`: 아무 값.

#### 돌려주는 값

심볼.

#### 에러

없다.

#### 예제

**여러 값의 타입**

```fung run
print(type_of(1), type_of(1.5), type_of("a"), type_of(nil), type_of('x), type_of(2s))
print(type_of([1]), type_of({a: 1}), type_of((1, 2)), type_of(0..3), type_of(print))
```

**태그 값은 태그 이름**

```fung run
print(type_of(Ok(1)), type_of(Err("x")), type_of(Circle(3)))
```

**입구에서 타입 검사하기**

```fung run exit=1 error=E0803
fn port_of(x) = match type_of(x):
  'int => x
  'str => parse_int(x)!
  t    => fail("port must be int or str, got ${t}")
;;

print(port_of(8080), port_of("9090"))
print(port_of(1.5))
```

#### 같이 보기

[값과 타입](../language/values.html), [`is_ok`](results.html#fn-is_ok), [match와 패턴](../language/match.html)

:::

:::fn int(x: int | float)

수를 정수로 바꾼다. 실수는 소수점 아래를 버린다.

#### 설명

- 실수: 0 쪽으로 버린다(`int(3.9) == 3`, `int(-3.9) == -3`). 정수 범위(64비트)를 넘는 실수는 에러다.
- 정수: 그대로.

`int`는 수 사이의 변환만 한다. 글(`"42"`)을 주면 다른 타입을 넘긴 것이라 E0403이고, 글에서 정수를 읽는 것은 [`parse_int`](#fn-parse_int)다: 틀릴 리 없는 글이면 `parse_int(s)!`, 틀릴 수 있으면 `parse_int(s)`의 `Err`를 다룬다. 그 밖의 타입(`bool`, `nil` 등)도 E0403이다.

#### 매개변수

- `x`: `float`, `int`.

#### 돌려주는 값

정수.

#### 에러

- 수가 아니면 E0403(``argument `x` must be int | float, got str``). 리터럴이면 실행하기 전에 잡는다. 글이면 도움말이 `parse_int(s)!`를 알려 준다.
- 정수 범위를 넘는 실수, `inf`, `nan`이면 런타임 에러 E0513(`cannot convert 1e30 to int`).

#### 예제

**실수에서**

```fung run
print(int(3.9), int(-3.9), int(2.5e3), int(7))
```

**글은 parse_int로 읽는다**

```fung run exit=2 error=E0403
print(int("42"))
```

```fung run
print(parse_int("42")! + 1)
```

**정수에 담기지 않는 실수**

```fung run exit=1 error=E0513
print(int(1e30))
```

#### 같이 보기

[`parse_int`](#fn-parse_int), [`float`](#fn-float), [E0403](../errors.html#E0403), [E0513](../errors.html#E0513)

:::

:::fn float(x: int | float)

수를 실수로 바꾼다.

#### 설명

- 정수: 같은 값의 실수(`float(3)`은 `3.0`). 2^53을 넘어 정확히 담기지 않는 정수는 가장 가까운 실수가 된다. 정수와 실수를 섞은 계산은 이때 에러(E0523)이므로, 일부러 반올림하려면 `float(n)`을 쓴다.
- 실수: 그대로.

글을 주면 다른 타입을 넘긴 것이라 E0403이고, 글에서 실수를 읽는 것은 [`parse_float`](#fn-parse_float)다.

#### 매개변수

- `x`: `int`, `float`.

#### 돌려주는 값

실수.

#### 에러

수가 아니면 E0403(리터럴이면 실행하기 전에). 글이면 도움말이 `parse_float(s)!`를 알려 준다.

#### 예제

**정수에서**

```fung run
print(float(3), float(2.5))
print(7 // 2, float(7) / 2)
```

**글은 parse_float로 읽는다**

```fung run exit=2 error=E0403
print(float("2.5"))
```

#### 같이 보기

[`parse_float`](#fn-parse_float), [`int`](#fn-int)

:::

:::fn str(x)

값을 문자열로 바꾼다. 문자열이면 그대로, 아니면 리터럴 모양의 문자열.

#### 설명

[`print`](io.html#fn-print)가 값을 찍을 때와 같은 글자를 만든다. 바깥의 문자열은 따옴표 없이 그대로 돌려주고, 리스트·맵 안의 문자열에는 따옴표가 붙는다. 실수는 정수 꼴이라도 `.0`을 남긴다(`str(1.0)`은 `"1.0"`). 기간은 `2m`처럼, 심볼은 `'ok`처럼 바뀐다.

문자열을 이어 붙이는 `+`는 양쪽이 문자열이어야 하므로 수를 섞을 때 `str`을 쓴다. 보통은 보간 `"${x}"`가 더 짧다(보간도 같은 규칙으로 바꾼다). 다만 보간은 `nil`, `Ok`·`Err`, 핸들을 받지 않으므로(E0519), 그런 값을 글로 쓸 때는 `str(r)`이다. 맵의 키는 문자열이어야 해서 수로 묶을 때도 쓴다([`group_by`](collections.html#fn-group_by)).

#### 매개변수

- `x`: 아무 값.

#### 돌려주는 값

문자열.

#### 에러

없다.

#### 예제

**여러 값을 문자열로**

```fung run
print(str(42) + "!", str(1.0), str(2m), str('ok), str(nil))
print(str(["a", 1]), str({k: "v"}), str(Ok("a")))
```

**`+`로 이을 때와 보간**

```fung run
n = 3
print("found " + str(n) + " hosts")
print("found ${n} hosts")
```

#### 같이 보기

[`print`](io.html#fn-print), [`join`](strings.html#fn-join), [`int`](#fn-int)

:::

:::fn sym(x: str | sym)

이름 모양의 문자열을 심볼로 바꾼다(`sym("ok") == 'ok`).

#### 설명

심볼은 이름만 있는 값이다. 문자열과 심볼은 결코 같지 않으므로(`"ok" == 'ok`는 `false`) 파일이나 JSON에서 읽은 `"not_found"`를 `'not_found`와 견주려면 먼저 `sym`으로 바꾼다.

받는 문자열은 심볼 리터럴이 `'` 뒤에 받는 것과 같다: 글자나 `_`로 시작하고 글자·숫자·`_`가 이어지는 것(`"ok"`, `"_x"`, `"a1"`, `"한글"`, `"Red"`). 대문자로 시작하는 태그 모양도 되므로, 설정에서 읽은 `"Red"`를 `type color = Red | Green`의 값으로 바꿀 수 있다. 빈 문자열, 숫자로 시작하는 것, 공백이나 `-`가 든 것은 E0513이다. 심볼이면 그대로 돌려준다.

:::box mistake 외부 입력을 그대로 심볼로 만들지 않는다

만든 심볼은 프로그램이 끝날 때까지 해제되지 않는다. 요청 값이나 로그의 낱말처럼 종류에 끝이 없는 입력을 `sym`에 넣으면 메모리가 계속 는다. 정해진 몇 개의 이름(상태, 명령 이름)만 바꾸고, 나머지는 문자열로 다룬다. `sym`은 이름 모양이 아닌 글에 `Err`를 돌려주지 않고 런타임 에러(E0513)로 멈추므로, 바깥 글은 먼저 허용 목록으로 검사한 뒤 바꾼다: `state in ["ok", "failed"] then sym(state) else …`.

:::

#### 매개변수

- `x`: 문자열 또는 심볼.

#### 돌려주는 값

심볼.

#### 에러

- 문자열도 심볼도 아니면 E0403(리터럴이면 실행하기 전에).
- 문자열이 이름 모양이 아니면 런타임 에러 E0513(`cannot convert "not-found" to sym`).

#### 예제

**문자열을 심볼과 견주기**

```fung run
status = "not_found"
print(sym(status) == 'not_found)
```

**정해진 이름만 받아 match로 가르기**

```fung run
fn handle(cmd) = match sym(cmd):
  'start => "starting"
  'stop  => "stopping"
  _      => "unknown command"
;;

print(handle("start"), handle("stop"))
```

**이름 모양이 아닌 문자열**

```fung run exit=1 error=E0513
print(sym("not-found"))
```

#### 같이 보기

[`sym_name`](#fn-sym_name), [비교와 동일성](../language/values.html), [`str`](#fn-str)

:::

:::fn sym_name(s: sym)

심볼의 이름을 문자열로 돌려준다(`sym_name('ok) == "ok"`). [`sym`](#fn-sym)의 반대다.

#### 설명

`str('ok)`는 값을 보이는 모양 그대로 `"'ok"`를 준다. 사람이 읽는 글, 명령의 출력, 파일 이름, HTTP 헤더처럼 이름만 필요한 곳에는 `sym_name`을 쓴다. 값 없는 태그(`Red`)도 심볼이므로 `sym_name(Red)`는 `"Red"`다.

#### 매개변수

- `s`: 심볼.

#### 돌려주는 값

문자열.

#### 에러

심볼이 아니면 런타임 에러 E0403(``argument `s` must be sym, got str``).

#### 예제

**상태를 글로**

```fung run
status = 'not_found
print("status: ${sym_name(status)}", str(status), sym_name(Red))
```

**문자열은 받지 않는다**

```fung run exit=2 error=E0403
print(sym_name("ok"))
```

#### 같이 보기

[`sym`](#fn-sym), [`str`](#fn-str)

:::

:::fn parse_int(s: str)

문자열을 정수로 읽어 `Ok(정수)` 또는 `Err({kind: 'parse, message})`를 돌려준다.

#### 설명

소스의 [정수 리터럴](../language/lexical.html) 문법에 앞의 부호 `-`·`+` 하나를 더한 것을 받는다. 자리 구분 `_`(`"1_000"`), 진법 접두사(`"0x1f"`, `"0o755"`, `"0b101"`)가 된다. 앞뒤 공백, 소수점(`"1.5"`), 앞의 0(`"007"`: 8진수는 `"0o7"`, 리터럴과 같은 이유로 거절), 대문자 접두사(`"0X1F"`)는 받지 않는다. 이 규칙은 `parse_float`·`parse_dur`가 모두 같다. 앞뒤 공백이 있을 수 있으면 먼저 [`trim`](strings.html#fn-trim)한다.

읽지 못하면 런타임 에러 대신 `Err` 값을 돌려준다. 사용자 입력, 설정 값, 외부 명령 출력처럼 틀릴 수 있는 글은 그 `Err`를 다루고, 틀렸다면 코드가 틀린 글(이미 검사한 글, 프로그램 안의 상수)은 `parse_int(s)!`로 곧바로 꺼낸다.

#### 매개변수

- `s`: 문자열. 문자열이 아니면 E0403(코드의 잘못이다).

#### 돌려주는 값

`Ok(정수)` 또는 `Err({kind: 'parse, message: "not an integer: …"})`. 메시지는 입력을 따옴표로 보인다(`not an integer: " 1"`).

#### 에러

`s`가 문자열이 아니면 런타임 에러 E0403.

#### 예제

**성공과 실패**

```fung run
print(parse_int("1_000"), parse_int("-7"))
print(parse_int("x"))
print(parse_int(" 1"))
```

**틀릴 리 없는 글: `!`로 꺼내기**

```fung run
print(parse_int("0o755")! + 1, parse_int(trim(" 4\n"))!)
```

**기본값으로 물러나기**

```fung run
port = parse_int(env("PORT") ~ "") ~! 8080
print(port)
```

`PORT`가 없거나 수가 아니면 `8080`이다. `~`가 없는 변수를 빈 글로 바꾸고, `~!`가 모든 `Err`를 기본값으로 바꾼다.

**여러 개를 한 번에: 하나라도 틀리면 Err**

```fung run
print(["1", "2", "3"] |> try_map(parse_int))
print(["1", "two", "3"] |> try_map(parse_int))
```

#### 같이 보기

[`int`](#fn-int), [`trim`](strings.html#fn-trim), [`try_map`](collections.html#fn-try_map), [결과값과 에러](../language/results.html)

:::

:::fn parse_float(s: str)

문자열을 실수로 읽어 `Ok(실수)` 또는 `Err({kind: 'parse, message})`를 돌려준다.

#### 설명

실수 리터럴 문법(10진 정수 꼴도 된다)에 앞의 부호 하나를 더한 것을 받는다([`parse_int`](#fn-parse_int)와 같은 규칙). 정수 꼴, 지수, `_`가 된다: `"2.5"`, `"-1e3"`, `"42"`, `"1_000.5"`. 정수 꼴은 뒤에 `.0`을 붙인 실수 리터럴로 읽으므로 범위는 정수가 아니라 실수의 것이다: `parse_float("18446744073709551615")`는 `Ok(18446744073709552000.0)`이고, 2^53을 넘어 정확히 담기지 않는 수는 리터럴처럼 가장 가까운 실수가 된다. `"-0"`은 `-0.0`이다. 점 앞이나 뒤가 빈 꼴(`".5"`, `"1."`), 대문자 지수(`"1E5"`), 앞의 0(`"01.5"`), 진법 접두사가 붙은 수(`"0x10"`: [`parse_int`](#fn-parse_int)는 받는다), 앞뒤 공백, `"NaN"`·`"inf"`, 실수 범위를 넘는 수(`"1e400"`), 0이 아닌데 0으로 반올림되는 수(`"1e-400"`)는 거부한다. fung의 실수는 `NaN`·`Inf`가 될 수 없고, 리터럴처럼 값을 말없이 잃지 않기 때문이다.

#### 매개변수

- `s`: 문자열.

#### 돌려주는 값

`Ok(실수)` 또는 `Err({kind: 'parse, message: "not a number: …"})`.

#### 에러

`s`가 문자열이 아니면 런타임 에러 E0403.

#### 예제

**성공과 실패**

```fung run
print(parse_float("2.5"), parse_float("3"), parse_float("1e3"))
print(parse_float(".5"))
```

**match로 가르기**

```fung run
fn ratio(s) = match parse_float(s):
  Ok(x)  => "ratio ${x}"
  Err(e) => "skip: ${e.message}"
;;

print(ratio("0.75"))
print(ratio("high"))
```

#### 같이 보기

[`float`](#fn-float), [`parse_int`](#fn-parse_int)

:::

:::fn parse_dur(s: str)

기간 리터럴 문법의 문자열(`"1h30m"`, `"500ms"`)을 `Ok(dur)` 또는 `Err({kind: 'parse, message})`로 읽는다.

#### 설명

`--timeout 30s` 같은 명령줄 옵션이나 설정 값을 기간으로 바꿀 때 쓴다. 받는 문법은 소스의 [기간 리터럴](../language/lexical.html)과 같다: 단위는 `h` `m` `s` `ms` 넷이고 큰 것부터 붙여 쓰며(`"1h30m"`), 앞에 부호 `-`·`+` 하나를 바로 붙일 수 있고, 마지막 성분은 소수도 된다(`"1.5s"`는 `1s500ms`). [`parse_int`](#fn-parse_int)와 같은 규칙이라 앞뒤 공백(`" 5s"`, 명령 출력 끝의 `"5s\n"`)은 받지 않는다: 먼저 [`trim`](strings.html#fn-trim)한다. 앞의 0(`"01s"`), 사이의 공백(`"1h 30m"`, `"- 5s"`), 뒤의 주석(`"5s # x"`), 작은 단위를 먼저 쓴 것(`"1m1h"`), 모르는 단위(`"2d"`, `"2us"`)는 거부한다.

얻은 기간은 [`sleep`](concurrency.html#fn-sleep), [`timeout`](concurrency.html#fn-timeout), 시각 계산에 그대로 쓴다. 기간끼리는 비교할 수 있다.

#### 매개변수

- `s`: 문자열.

#### 돌려주는 값

`Ok(기간)` 또는 `Err({kind: 'parse, message: "not a duration: …"})`.

#### 에러

`s`가 문자열이 아니면 런타임 에러 E0403.

#### 예제

**여러 꼴**

```fung run
print(parse_dur("90s")!, parse_dur(trim(" 1h30m\n"))!, parse_dur("1.5s")!, parse_dur("-5s")!)
print(parse_dur("soon"))
print(parse_dur("1h 30m"))
```

**옵션 값을 검사하고 상한 두기**

```fung run args="45m"
limit = parse_dur(args[0])!
print(limit > 30m then "too long, using 30m" else "using ${limit}")
```

#### 같이 보기

[값과 타입](../language/values.html), [`timeout`](concurrency.html#fn-timeout), [`sleep`](concurrency.html#fn-sleep), [`cli` 모듈](../modules/cli.html)

:::
