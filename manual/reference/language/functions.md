---
description: fn, 람다, 인자 규약, 기본값, 클로저, 꼬리 호출.
lede: <code>fn</code>, 람다, 인자 규약, 기본값, 클로저, 꼬리 호출.
---
# 함수

```fung run
# 식 하나짜리
fn add(a, b) = a + b

# 블록 본문: 마지막 식이 반환값
fn report(dir):
  n = len(dir)
  "${dir}: ${n}"
;;

# 람다: 본문은 식 하나
double = x => x * 2
both = (a, b) => a + b
later = () => print("run")

# 익명 함수: 여러 문장이 필요할 때
shout = fn(s):
  t = upper(s)
  t + "!"
;;

print(add(1, 2), report("logs"), double(4), both(1, 2), shout("hi"))
later()
```

<h3>인자</h3>
<ul>
  <li>순서는 필수 → 기본값 있는 것 → 마지막에 <code>...rest</code> 하나(남는 위치 인자를 리스트로 받음).</li>
  <li>기본값은 호출할 때마다 왼쪽부터 평가되고, 앞 인자를 참조할 수 있다. 기본값은 본문 블록 안에 있다: 뒤 매개변수나 자기 이름, 본문의 문장이 묶는 이름을 읽으면 E0204다(그 이름이 prelude 함수의 이름이어도, <a href="scope.html">변수와 스코프</a>). 기본값과 <code>...rest</code>는 <code>fn</code>과 익명 <code>fn(…):</code>에서 쓴다(람다 <code>=&gt;</code>에는 없다).</li>
  <li>호출할 때 위치 인자 뒤에 이름 붙인 인자를 쓴다: <code>exec(cmd, cwd: dir)</code>. 내장 함수와 람다도 똑같다(<code>f = (a, b) =&gt; a - b</code>이면 <code>f(b: 1, a: 10)</code>은 9).</li>
  <li>호출의 마지막 위치 인자 자리에 <code>...xs</code>를 하나 쓰면 리스트나 범위 <code>xs</code>의 원소가 그 자리부터의 위치 인자가 된다: <code>f(a, ...xs, k: v)</code>. 다른 위치 인자 앞, 리스트 리터럴(<code>[a, ...xs]</code>는 <code>[a] + xs</code>로), 태그의 값에는 쓸 수 없다(E0133). 이름 붙인 인자도 태그의 값에는 쓸 수 없다(E0121: <code>Point(x: 1)</code>). 리스트·범위가 아닌 값을 펼치면 런타임 에러 E0506.</li>
  <li>인자 개수가 맞지 않거나(E0402·E0407), 같은 매개변수에 인자를 두 번 주거나(위치와 이름으로든, 같은 이름 두 번이든 E0405), 모르는 이름이면(E0406) 에러다. 호출 대상이 소스에 드러나면 컴파일 때 같은 번호와 문구로 잡는다: 가려지지 않은 최상위 <code>fn</code>, 블록 안의 <code>fn</code>, prelude 함수, import한 모듈의 함수, 바로 부르는 함수 리터럴(<code>(x =&gt; x)(1)</code>), 그리고 <code>이름 = 함수</code>로 직접 묶은 이름이다(함수는 람다, 익명 <code>fn</code>, 함수의 이름, 모듈 멤버, 이들의 부분 적용 <code>f(a, _)</code>). 이름은 어디서나 한 번만 묶이므로 어느 블록의 이름이든 같다(<code>plus = add</code>, <code>f = x =&gt; x</code>). 구조 분해로 받은 이름은 패턴이 튜플·리스트·맵·태그 어느 것이든 부를 때 검사한다(<code>(f, g) = (x =&gt; x, len)</code> 뒤의 <code>f(1, 2)</code>는 그 줄이 실행될 때 E0402). 함수가 아닌 값이 묶인 이름도 따라가지 않는다: <code>f = 1</code> 뒤의 <code>f(2)</code>는 실행할 때 E0401이다(<a href="conditions.html">조건</a>의 "리터럴"). 그 밖(매개변수로 받은 함수, 고르거나 계산한 함수 <code>c then g else h</code>·<code>pick()</code>)은 호출할 때 잡는다. 펼친 인자 <code>...xs</code>는 위치 인자가 0개 이상 더 온다는 뜻이다: 더 와도 없어지지 않는 에러(넘침 E0402, 겹침 E0405, 모르는 이름 E0406)는 컴파일 때, 더 오면 없어질 수 있는 에러(빠짐 E0407)는 호출할 때 잡는다(<code>f(1, ...xs, a: 2)</code>는 <code>a</code>를 두 번 준 것이라 컴파일 때 E0405이고, 넘침은 넘긴 개수를 <code>got at least N</code>으로 적는다). 매개변수를 이름으로 드는 에러(E0403·E0405·E0407)는 <code>note:</code> 줄이 그 매개변수가 어느 함수의 것인지 말하고, 내가 쓴 함수면 선언이 있는 파일과 줄도 적는다: 에러의 위치는 호출이고, 그 호출이 다른 함수의 것일 수 있어서다(<code>map(rows, first)</code>에서 틀린 것이 <code>first</code>가 받은 원소일 때). 아는 함수의 순수 표시(<a href="blocks.html">E0234</a>)도 같은 판정이다: <code>s = sort</code>이면 문장 <code>s(xs)</code>는 E0234.</li>
  <li>매개변수는 본문의 지역 이름이다. 보이는 바깥 이름(바깥 지역, 최상위 이름, import한 이름)과 같은 이름이면 E0238이고(prelude 함수와 같은 이름은 된다: 본문에서 그 함수를 가린다), 본문과 뒤 매개변수의 기본값 어디서도 읽지 않으면 E0239다(<a href="scope.html">변수와 스코프</a>). 받기만 하는 매개변수는 <code>_</code>로 시작한다: <code>on_fail: _e =&gt; nil</code>. 람다·<code>for</code>·<code>match</code> 패턴이 묶는 이름도 같다.</li>
  <li>매개변수 자리에 구조 분해 패턴(<code>_</code>, 튜플, 리스트, 맵, 태그)을 쓸 수 있다: <code>fn dist((x, y)) = …</code>, <code>pairs(m) |&gt; map(((k, v)) =&gt; k)</code>. <code>fn</code>과 람다가 같고, 대입·<code>for</code>와 같은 <a href="match.html">구조 분해 패턴</a>이라 맨 바깥의 리터럴(<code>(1) =&gt; …</code>)은 매개변수가 될 수 없고(E0110), 인자 없는 태그(<code>fn f(Red)</code>)는 대문자 이름을 묶는 것이라 E0225다(값으로 고르려면 <code>match</code>). 인자가 패턴에 맞지 않으면 그 값을 넘긴 호출에서 멈춘다(E0602): 에러의 위치가 그 호출이고 <code>note:</code> 줄이 어느 함수의 몇째 매개변수인지 알려 준다. <a href="types.html">타입 표기</a>에 맞지 않는 인자(E0403)와 같은 꼴이고, 꼬리 호출이어도, <code>map</code> 같은 함수가 부를 때도 같다. 타입과 패턴은 매개변수를 적은 순서로 본다.</li>
</ul>

```fung run
fn greet(name, greeting = "hello", ...extra) = "${greeting}, ${name}${join(extra)}"
print(greet("fung"), greet("fung", greeting: "hi"), greet("fung", "yo", "!", "?"))
fn log(level, ...parts) = print("[${level}]", ...parts)
log("info", "started", 3)
```

<h3>평가 순서</h3>
<p>언제나 <strong>왼쪽에서 오른쪽</strong>이다: 호출의 인자, 리스트·맵·튜플 리터럴의 원소, 이항 연산의 두 피연산자(파이프 <code>x |&gt; f</code>의 <code>x</code>와 <code>f</code>도), 문자열 보간의 조각. <code>and</code>·<code>or</code>·<code>then … else</code>·<code>~</code>·<code>~!</code>는 단락 평가라 오른쪽은 필요할 때만 평가한다.</p>

```fung run
fn say(x):
  print(x)
  x
;;
xs = [say(1), say(2)]
n = say(3) + say(4)
v = say(5) ~ say(6)
w = false and say(7)
print(xs, n, v, w)
```

<h3>람다의 본문</h3>
<p>람다 <code>=&gt;</code>의 본문은 식 하나이고 <strong>가능한 한 길게</strong> 읽는다. <code>then … else</code>보다도 낮으므로 <code>x =&gt; x &gt; 0 then "pos" else "neg"</code>는 조건식 전체가 본문이다. 그래서 람다는 연산자의 피연산자가 될 수 없다: 식의 한 조각으로 쓰려면 괄호로 감싼다(<code>1 + x =&gt; x</code>, <code>v |&gt; x =&gt; x + 1</code>은 E0110). 인자, 리스트 원소, 대입의 오른쪽, <code>then … else</code>의 가지에는 그대로 쓴다.</p>
<p>람다는 식 하나짜리 익명 <code>fn</code>이고 뜻이 같다: <code>x =&gt; e</code>는 <code>fn(x): e ;;</code>다. 본문의 <code>?</code>와 <code>return</code>은 <code>fn f() = 식</code>의 본문과 같은 규칙으로 <strong>그 람다에서</strong> 돌아온다(<code>return</code>은 본문 전체이거나 가지의 끝, 그 밖은 E0132). 바깥 함수에서 돌아가지 않는다는 것을 잊지 않는다: <code>map(xs, s =&gt; parse_int(s)?)</code>는 첫 실패에서 멈추지 않고 <code>Err</code>를 원소로 담은 리스트를 만든다. 첫 실패에서 멈추려면 <code>try_map(xs, parse_int)</code>를 쓴다.</p>

```fung run
f = x => x > 0 then "pos" else "neg"
print(f(1), f(-1))
```

<h3>반환</h3>
<p>마지막 식의 값을 돌려준다. 일찍 빠져나갈 때는 <code>return 식</code>(값 없으면 <code>nil</code>). <code>return</code>은 감싸는 함수(<code>fn</code>, 익명 <code>fn</code>, 람다)에서 돌아오고, <code>test</code> 본문에서는 그 시험을 끝낸다(<a href="testing.html">테스트</a>). 돌아갈 곳이 없는 자리에서는 쓸 수 없다(E0211): 파일의 최상위(<code>exit()</code>를 쓴다), <code>for</code> 본문(<a href="for.html">for</a>), 매개변수 기본값 안(기본값은 본문보다 먼저 계산된다). 함수에서 일찍 돌아가는 <code>?</code>도 같은 자리에서 같은 에러다(최상위에서는 <code>!</code>를 쓴다).</p>
<p><code>return</code>은 <strong>문장</strong>이거나 <strong>가지의 끝</strong>이다. 가지는 필요할 때만 평가하는 자리다: <code>if</code>·<code>match</code> 절의 본문, <code>then … else</code>의 두 가지, <code>~</code>·<code>~!</code>·<code>and</code>·<code>or</code>의 오른쪽, 그리고 <code>fn f() = …</code>의 본문. 꼬리 호출이 되는 자리와 같은 목록이다. 그래서 <code>port = env("PORT") ~ return Err("PORT is not set")</code>처럼 쓸 수 있다. <code>return</code>은 뒤따르는 식 전체를 값으로 가져간다: <code>a ~ return b + 1</code>은 <code>b + 1</code>을 돌려준다. <strong>끝까지 갈 수 없는 식</strong>은 <code>return</code>, 그리고 모든 가지가 그런 식으로 끝나는 <code>if</code>(<code>else</code>가 있는 것)·<code>match</code>·<code>then … else</code>다. <code>fail(…)</code>·<code>exit(…)</code>는 호출이라 들지 않는다. 끝까지 갈 수 없는 식은 값을 내지 않으므로 문장이거나 가지의 끝이다: 값을 쓰는 자리(다른 연산자의 피연산자, 인자, 리스트·맵의 원소, 대입의 오른쪽, 조건, 보간)에 쓰면 E0132다. <code>x = return 1</code>도, <code>x = c then return 1 else return 2</code>도, <code>len(match … ;;)</code>의 모든 절이 <code>return</code>인 것도 같다. 괄호는 자리를 바꾸지 않는다: <code>a ~ (return b)</code>는 <code>a ~ return b</code>와 같고, <code>(return b) + 1</code>은 E0132다. 같은 블록에서 끝까지 갈 수 없는 문장 뒤의 문장은 결코 실행되지 않으므로 E0131이다.</p>
<h3>부분 적용</h3>
<p>호출 인자의 <code>_</code>는 그 자리를 비운 새 함수를 만든다. <code>f(a, _)</code>는 <code>x =&gt; f(a, x)</code>이고, <code>a</code>는 그 자리에서 한 번, 왼쪽부터 평가된다(새 함수를 부를 때마다가 아니다). 태그도 호출 형태라 같다: <code>map(xs, Ok(_))</code>. 자동 커링은 없다.</p>
<ul>
  <li><code>_</code>가 여럿이면 왼쪽부터 차례로 인자가 된다: <code>sub(_, _)</code>는 <code>(a, b) =&gt; sub(a, b)</code>.</li>
  <li>겹친 호출에서 <code>_</code>는 <strong>가장 안쪽 호출</strong>에 속한다: <code>map(xss, len(_))</code>의 <code>len(_)</code>은 <code>x =&gt; len(x)</code>다.</li>
  <li>이름 붙인 인자 자리에도 쓴다: <code>f(1, b: _)</code>는 <code>x =&gt; f(1, b: x)</code>다. 빈칸이 여럿이면 자리 인자의 빈칸이든 이름 인자의 빈칸이든 <strong>쓴 순서대로</strong> 새 함수의 인자가 된다(<code>f(user: _, port: _)</code>의 첫 인자는 <code>user</code>). 만들어진 함수의 인자에는 이름이 없다. 파이프 오른쪽 호출의 인자로는 쓸 수 없다(E0227, <a href="operators.html#pipe">파이프</a>).</li>
</ul>

```fung run
import path
files = ["a.txt", "b.txt"]
print(files |> map(path.join("/tmp", _)))
```

<h3>꼬리 호출</h3>
<p>함수 본문의 마지막 식, 꼬리 위치에 있는 <code>if</code>·<code>match</code>·<code>then … else</code>의 각 가지, 꼬리 위치의 <code>x |&gt; f(a)</code>에 있는 호출은 프레임을 재사용한다. 상태가 있는 반복은 이렇게 쓴다. 자기 재귀뿐 아니라 모든 꼬리 호출이 대상이다.</p>

```fung run
fn count(n, acc) = n == 0 then acc else count(n - 1, acc + 1)
print(count(1_000_000, 0))
```

<p><code>return f()</code>의 호출, <code>a ~ f()</code>·<code>a ~! f()</code>의 오른쪽, <code>a and f()</code>·<code>a or f()</code>의 오른쪽도 꼬리 위치면 꼬리 호출이다(<code>and</code>·<code>or</code>의 오른쪽은 bool이어야 하는데, 그 검사는 프레임이 이어받아 값이 돌아올 때 한다). 꼬리가 아닌 것: 연산자의 피연산자(<code>1 + f()</code>), <code>f()!</code>·<code>f()?</code>·<code>f() ~ b</code>·<code>f() ~! b</code>의 왼쪽, 다른 호출의 인자, <code>for</code> 본문의 마지막 문장(본문의 값은 아무도 받지 않는 자리라 그 값을 본문이 버린다). 반환 타입을 적은 함수도 꼬리 호출을 한다: 꼬리 호출은 프레임을 재사용하고, 프레임이 그 함수의 반환값 검사를 이어받아 프레임이 돌아올 때 한다(검사가 실패하면 E0404가 반환 타입을 적은 함수를 가리킨다). 이어받은 검사가 이미 있으면 다시 쌓지 않으므로 서로 부르는 함수도 일정한 공간에서 돈다. 한 번도 읽지 않는 이름(<code>_watch = stop_signal()</code>, 패턴의 <code>_x</code>, 매개변수 <code>_x</code>)이 쥔 값도 프레임이 이어받아 프레임이 돌아올 때 놓는다: 꼬리 호출은 스택을 아낄 뿐 뜻은 보통 호출과 같다. 그래서 꼬리 호출로 도는 반복에서 그런 이름을 묶으면 돌 때마다 값을 하나씩 쥔다. 쥘 뜻이 없는 값은 <code>_</code>로 받는다. 꼬리가 아닌 재귀는 깊이 100,000에서 "stack overflow" 에러다.</p>

```fung run
fn even(n) -> bool = n == 0 then true else odd(n - 1)
fn odd(n) -> bool = n == 0 then false else even(n - 1)
print(even(300_000))
```

## 경계 사례와 에러 {#edges}

인자 수가 틀리거나 없는 이름 인자를 주면 호출 자리에서 멈춘다. 호출 대상이 컴파일 때 정해지면 실행하기 전에 잡는다.

```fung run exit=2 error=E0407
fn add(a, b) = a + b
print(add(1, 2))
print(add(1))
```

함수가 묶인 이름으로 불러도 같다(이름의 묶기가 하나뿐이므로).

```fung run exit=2 error=E0402
fn add(a, b) = a + b
plus = add
print("ran")
print(plus(1, 2, 3))
```

패턴으로 적은 매개변수에 맞지 않는 인자는 그 값을 넘긴 호출에서 멈춘다. `report`의 호출은 꼬리 호출이지만 에러는 그 줄을 가리키고, `note:` 줄이 어느 매개변수인지 알려 준다.

```fung run exit=1 error=E0602
fn area((w, h)) = w * h
fn report(shape) = area(shape.size)
print(report({size: (2, 3)}))
print(report({size: [2, 3]}))
```

매개변수로 받은 함수 값이나 펼친 인자는 부를 때 센다.

```fung run exit=1 error=E0402
fn add(a, b) = a + b
xs = [1, 2]
print(add(...xs))
print(add(...xs + [3]))
```

펼칠 수 있는 것은 리스트와 범위뿐이고, 펼침은 마지막 위치 인자 자리에만 쓴다.

```fung run exit=2 error=E0506
print(...1..4)
print(..."abc")
```

```fung run exit=2 error=E0133
fn add(a, b) = a + b
print(add(...[1], 2))
```

같은 이름 인자를 두 번 주면 컴파일할 때 잡는다. 위치 인자와 이름 인자가 겹치는 것과 같은 에러다.

```fung run exit=2 error=E0405
fn f(a) = a
print(f(a: 1, a: 2))
```

꼬리가 아닌 재귀는 깊이 100,000에서 멈춘다. 꼬리 재귀나 `fold`로 쓴다.

```fung run exit=1 error=E0804
fn depth(n) = n == 0 then 0 else 1 + depth(n - 1)
print(depth(1000))
print(depth(200000))
```

부분 적용의 `_` 옆 인자는 새 함수를 만들 때 한 번 평가된다. `_`는 가장 안쪽 호출에 속한다.

```fung run
fn say(x):
  print(x)
  x
;;
fn sub(a, b) = a - b
g = sub(say(10), _)
print("made")
print(g(3), g(4), sub(_, _)(10, 3))
print(map([[1, 2], [3]], len(_)))
```

람다의 `?`는 람다에서 돌아온다. 바깥 함수가 아니다.

```fung run
fn ints(xs) = try_map(xs, s => Ok(parse_int(s)? * 2))
print(ints(["1", "2"]), ints(["1", "x"]))
print(map(["1", "x"], s => parse_int(s)? * 2))
```

`return` 문장 뒤의 문장은 실행되지 않으므로 에러다. 모든 가지가 `return`으로 끝나는 `if`·`match` 뒤도 같다.

```fung run exit=2 error=E0131
fn sign(n):
  if n < 0: return -1 ;;
  1
;;
print(sign(-5))
fn head(xs):
  return xs[0]
  print("never")
;;
```

이름 붙인 인자 자리도 비워 둘 수 있다.

```fung run
fn f(a, b) = a - b
g = f(1, b: _)
print(g(10), map([1, 2], f(10, b: _)))
```
