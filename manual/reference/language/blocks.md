---
description: 문장과 블록(: … ;;), 줄 이어짐.
lede: 문장과 블록(<code>:</code> … <code>;;</code>), 줄 이어짐.
---
# 문장과 블록

<ul>
  <li>문장은 줄바꿈이나 <code>;</code>로 나눈다. 빈 문장은 괜찮다.</li>
  <li>블록은 <code>:</code>로 열고 <code>;;</code>로 닫는다. 블록의 값은 마지막 식의 값이다.</li>
  <li>값을 아무도 쓰지 않는 자리(마지막이 아닌 식, 그런 자리의 <code>if</code>·<code>match</code> 가지의 끝과 <code>then … else</code>의 두 가지, 파일의 마지막 식)의 값은 버려진다. 버려지는 값이 <code>Err</code>면 E0606이다(<a href="results.html">결과값과 에러</a>).</li>
  <li>버려지는 자리의 식은 무언가를 해야 한다. 이름, 리터럴, 람다·익명 <code>fn</code>, 이름과 리터럴만 넘긴 부분 적용(<code>f(_, x)</code>), 그리고 그것들만으로 된 연산자·필드·인덱스·튜플·리스트·맵·태그 값(<code>Ok(1)</code>, <code>Red</code>, <code>Point(x, y)</code>)은 계산해도 아무 일이 없으므로 컴파일 에러다(E0234). 호출, 대입, <code>assert</code>, <code>return</code>, 효과가 있을 수 있는 호출이 든 식(<code>Ok(f())</code>, <code>h(g(), _)</code>)은 된다. 다만 <strong>효과가 없는 함수</strong>의 호출(<code>put(m, k, v)</code>, <code>sort(xs)</code>, <code>path.join(a, b)</code>, <code>fn double(n) = n * 2</code>의 <code>double(5)</code>처럼 값을 계산해 돌려줄 뿐인 것)은 인자와 상관없이 E0234다: 결과를 버리면 아무 일도 없었던 것이다. 효과가 없는 함수는 이렇게 정한다. Rust로 쓴 밑바닥 함수는 "계산만 한다"는 표시가 있는 것만이다(<code>spec/builtins.txt</code>의 <code>pure</code>, 표시가 없으면 효과가 있다). fung으로 쓴 함수(내 함수, 지역 <code>fn</code>, 람다·익명 <code>fn</code>, 부분 적용, prelude와 표준 모듈의 fung 함수)는 본문을 읽어 정한다: 본문에 효과가 있는 호출, 무엇을 부르는지 모르는 호출, <code>assert</code>, <code>!</code>(프로그램을 멈춘다)가 하나도 없으면 효과가 없다(서로 부르는 함수는 함께 정한다). 함수를 받는 함수는 받은 함수가 효과 없을 때만 효과가 없다: <code>map(xs, x =&gt; x * 2)</code>는 효과가 없고 <code>map(xs, x =&gt; print(x))</code>는 있다(밑바닥 함수는 타입이 <code>fn</code>인 매개변수로 받은 함수를 부른다). 받은 함수를 그것이 하는 일 때문에 돌리는 함수(<code>each</code>, <code>scope</code>, <code>timeout</code>, <code>with</code>, <code>supervise</code>)도 같은 규칙이다: <code>each(names, trim)</code>, <code>timeout(() =&gt; slow(n), 50ms)</code>는 아무 일도 하지 않거나 결과를 계산해 버릴 뿐이라 문장으로 쓰면 E0234다. 받은 함수를 본문에서 곧바로 부르든 안쪽 람다나 <code>for</code> 본문에서 부르든 같다: <code>fn total(xs, f) = sum(map(xs, f))</code>와 <code>sum(map(xs, x =&gt; f(x)))</code>는 같은 판정을 받는다. 호출이 매개변수를 비워 두면 그 매개변수가 받는 것은 기본값이고, 기본값은 소스에 적혀 있으므로 인자와 똑같이 본다: <code>fn sorted_on(xs, key = x =&gt; x) = sort_by(xs, key)</code>의 <code>sorted_on(names)</code>는 <code>sorted_on(names, x =&gt; x)</code>와 같은 판정을 받는다(둘 다 E0234). 받은 값이 무엇인지 모르면 효과가 있다고 본다. 컴파일 때 대상이 정해지는 호출(<a href="functions.html">함수</a>)에서만 정하고, 그 밖의 호출은 효과가 있다고 본다. 그런 호출의 인자가 모두 위의 효과 없는 식이면 호출도 효과 없는 식이라, 그것이 든 식(<code>len(xs) == 2</code>, <code>[sort(xs)]</code>, <code>Ok(upper(s))</code>)도 E0234다. 계산만 돌리려는 문장은 <code>_ = fib(30)</code>으로 쓴다. 맨 <code>nil</code>도 리터럴이라 같다: 할 일이 없는 가지는 비워 둔다(<code>else</code> 없는 <code>if</code>, 본문이 빈 <code>match</code> 절 <code>_ =&gt;</code>). 일부러 버리려면 <code>_ = 식</code>. 컬렉션 함수(<code>map</code>·<code>find</code>·<code>sort</code>·<code>take</code>·<code>first</code>·<code>zip</code> 등)는 받는 끝도 리스트처럼 읽어 값을 계산하는 함수다: 받는 끝을 넘겨도 결과를 버리는 문장은 E0234이고, 값을 꺼내 버리기만 하려면 <code>_ = take(rx, 2)</code>로 쓴다. 받는 끝에서 꺼내는 일이 효과로 세어지는 것은 <code>recv</code>·<code>recv_now</code>와 본문에 효과가 있는 <code>for</code>·<code>each</code>다. <code>for</code>는 문장으로 쓴 <code>each</code>라(<a href="for.html">for</a>) 같은 규칙을 따른다: 본문이 계산만 하면 그 <code>for</code>는 E0234이고, 그런 <code>for</code>만 도는 함수의 호출도 효과가 없다. 닫히기를 기다리는 것은 <code>wait_closed(rx)</code>, 받는 끝을 비우기만 하는 것은 <code>_ = each(rx, x =&gt; x)</code>로 쓴다. 실행 중에 계산된 <code>Err</code>를 버리면 여전히 E0606이다.</li>
  <li>들여쓰기는 의미가 없다. 같은 코드를 한 줄로도 쓸 수 있다.</li>
</ul>

```fung run
fn classify(n):
  if n < 0:
    "negative"
  else if n == 0:
    "zero"
  else:
    "positive"
  ;;
;;

fn classify_short(n) = if n < 0: "negative" else if n == 0: "zero" else: "positive" ;;
```

<p><code>;;</code>는 렉서가 항상 가장 길게 자른다. <code>a;;</code>는 <code>a</code>와 블록 끝이다.</p>

### 줄 이어짐 {#continuation}

<p>줄바꿈은 문장 끝이지만, 다음 둘 중 하나면 식이 다음 줄로 이어진다. 괄호 안에서도 밖에서도 같다.</p>
<ol>
  <li>줄이 식을 끝낼 수 없는 토큰으로 끝날 때: 이항 연산자(<code>+</code> <code>-</code> <code>*</code> <code>/</code> <code>//</code> <code>%</code> <code>**</code> <code>==</code> <code>!=</code> <code>&lt;</code> <code>&gt;</code> <code>&lt;=</code> <code>&gt;=</code> <code>in</code> <code>~</code> <code>~!</code> <code>|&gt;</code> <code>..</code> <code>..=</code> <code>and</code> <code>or</code>), <code>not</code>, <code>,</code>, <code>=</code>, <code>=&gt;</code>, <code>-&gt;</code>, <code>.</code>, 패턴 대안과 타입 유니온의 <code>|</code>, <code>for</code> 머리의 <code>in</code>, <code>then</code>, <code>else</code>, 여는 괄호, <code>:</code>(블록 시작, 맵의 키·이름 붙인 인자·매개변수 뒤).</li>
  <li>다음 줄이 이어짐 전용 토큰으로 시작할 때: <code>|&gt;</code> <code>.</code> <code>~</code> <code>~!</code> <code>and</code> <code>or</code> <code>then</code> <code>else</code>. 이 토큰들로는 문장을 시작할 수 없으니 모호하지 않다.</li>
</ol>

<p>괄호 <code>()</code> <code>[]</code> <code>{}</code> 안의 줄바꿈은 원소 사이와 여닫는 괄호 옆에서 공백이다. 그래서 원소를 줄마다 쓸 수 있다. 그러나 두 줄을 한 식으로 잇지는 않는다: 원소 하나가 줄을 넘으려면 위의 두 규칙을 따른다. 맵 항목의 키와 <code>:</code>, 슬라이스의 끝과 <code>..</code>, 매개변수와 <code>:</code>·<code>=</code>, <code>if</code>·<code>for</code>·<code>fn</code>의 머리와 블록의 <code>:</code>도 한 원소 안이라 같은 줄에 쓴다(<code>{a⏎: 1}</code>, <code>xs[1⏎..]</code>는 E0110). 쉼표를 빠뜨린 <code>[1⏎ -1]</code>은 <code>[1 - 1]</code>이 아니라 에러다(E0110, 노트가 쉼표가 와야 한다고 알려 준다). 괄호 안에서 <code>fn(x):</code>처럼 블록이 열리면 그 <code>;;</code>까지는 줄바꿈이 다시 문장 구분자다.</p>

<p><code>-</code>는 이어짐 전용 토큰이 아니다(<code>-x</code>는 그것만으로 식이다). 그래서 앞 문장의 다음 줄을 <code>-</code>로 시작하면 컴파일 에러 E0136이다: 앞 줄을 이으려던 것이라면 앞 줄은 버려지는 문장이 되고 <code>-2</code>가 그 자리의 값이 되기 때문이다. 여러 줄에 걸친 식은 연산자를 줄 끝에 두고, 음수 값을 한 줄에 홀로 쓰려면 괄호로 감싼다(<code>(-x)</code>). 파일과 블록의 첫 문장, 여는 것과 같은 줄의 문장(<code>_ =&gt; -1</code>, <code>if c: -1 else: 1 ;;</code>), <code>;</code> 뒤의 문장은 이을 앞 줄이 없으므로 된다.</p>

```fung run
names = ["b.log", "a.txt", "c.log"]
logs = names
  |> filter(n => ends_with(n, ".log"))
  |> sort
ok = len(logs) > 0
  and all(logs, n => n != "")
print(logs, ok)
```

## 경계 사례와 에러 {#edges}

버려지는 자리에서 아무 일도 하지 않는 식은 에러다. 괄호를 잊은 호출과 `=` 대신 쓴 `==`가 흔한 경우다.

```fung run exit=2 error=E0234
count = 3
count == 4
print(count)
```

앞 문장의 다음 줄은 `-`로 시작할 수 없다. 앞 줄이 호출이면 조용히 버려지고 `-a`가 반환값이 되기 때문이다.

```fung run exit=2 error=E0136
fn double(n) = n * 2
fn f(a):
  double(a)
  -a
;;
print(f(5))
```

괄호 안에서도 줄바꿈이 두 줄을 한 식으로 잇지 않는다. 쉼표를 빠뜨리면 에러다.

```fung run exit=2 error=E0110
xs = [
  1
  -1
]
print(xs)
```

한 원소 안의 줄바꿈도 같다. 맵 항목의 키와 `:` 사이에서 줄을 바꾸면 에러다(`:`로 끝난 줄은 규칙 1로 이어진다).

```fung run exit=2 error=E0110
m = {
  name
    : "fung"
}
print(m)
```

연산자를 줄 끝에 두면 한 식으로 이어진다.

```fung run
fn f(a) = a -
  2
print(f(5))
```

블록은 `;;`로 닫는다. 닫지 않고 파일이 끝나면 어디서 시작했는지와 함께 멈춘다.

```fung run exit=2 error=E0110
fn f(x):
  x + 1
print(f(1))
```

블록의 값은 마지막 식이다. 마지막 문장이 대입이면 그 블록의 값은 `nil`이라, 값으로 쓰면 에러다(E0224). 빈 블록이나 `assert`·`fn` 정의로 끝나는 블록도 값으로 쓰면 같은 에러다. `nil`이 뜻이면 마지막 줄에 `nil`을 쓴다.

```fung run exit=2 error=E0224
fn f(x):
  y = x + 1
;;
print(f(1))
```

효과가 없는 함수를 문장으로 부르는 것도 같다. `put`은 바뀐 사본을 돌려줄 뿐 `m`을 바꾸지 않는다. 내가 쓴 함수도 본문이 계산만 하면 같다.

```fung run exit=2 error=E0234
m = {a: 1}
put(m, "b", 2)
print(m)
```

```fung run exit=2 error=E0234
fn with_port(c, p) = put(c, "port", p)
cfg = {host: "a"}
with_port(cfg, 80)
print(cfg)
```

그런 호출만으로 된 식도 아무 일을 하지 않는다. `=` 대신 쓴 `==`가 호출과 견주어도 E0234다.

```fung run exit=2 error=E0234
xs = [1, 2]
count = 0
count == len(xs)
print(count)
```
