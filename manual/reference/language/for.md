---
description: for 문장, 순회 대상, 본문의 값.
lede: <code>for</code> 문장, 순회 대상, 본문의 값.
---
# for

<p><code>for</code>는 문장이고 값이 없다. <code>each(xs, x => …)</code>를 문장으로 쓴 편의용 설탕이라 <code>for</code>로만 할 수 있는 일은 없고, 쓰는 사람에게 주는 것은 둘이다: 패턴의 괄호 한 겹(<code>for (k, v) in …</code>)과 읽는 순서. 본문이 낸 값은 아무도 받지 않는다. 문장이 남긴 값과 같아서 본문 끝의 효과 없는 식은 E0234이고 <code>Err</code>는 E0606이다. 리스트를 만드는 것은 <code>map</code>이다. 순회 대상은 리스트, 범위, 채널의 받는 끝(값이 올 때마다, 닫히면 끝)이다. 문자열과 맵은 <code>chars(s)</code>, <code>pairs(m)</code>으로 리스트로 바꿔서 돈다.</p>

```fung run
for (k, v) in pairs({a: 1, b: 2}):
  print("${k} = ${v}")
;;
squares = map(1..=3, x => x * x)
print(squares)
```

<p>문장이므로 식이 올 자리(대입의 오른쪽, 인자, <code>fn f() = …</code>의 본문, 람다의 본문)에는 쓸 수 없고(E0110), 값으로 쓰이는 블록은 <code>for</code>로 끝날 수 없다(E0224). 함수의 본문이 그런 블록이다: <code>for</code>로 일을 마치는 함수는 내놓을 값을 마지막에 적고, 내놓을 것이 없으면 <code>nil</code>로 맺는다.</p>

```fung run
fn show_all(xs):
  for x in xs: print(x) ;;
  nil
;;
show_all(["a", "b"])
```

<p>본문은 <code>each</code>에 넘길 함수의 본문이다. 그래서 본문 안의 <code>return</code>과 <code>?</code>는 돌아갈 함수가 없는 자리의 것이라 컴파일 에러 E0211이다: 쓰는 사람이 기대하는 뜻(바깥 함수에서 돌아가기)으로 옮길 수 없고, 그 원소만 끝내는 뜻으로 받으면 <code>return x</code>가 조용히 "다음 원소로"가 되기 때문이다. 이것은 설탕의 한계이고, 같은 함수를 람다나 익명 <code>fn</code>으로 쓰면 <code>return</code>·<code>?</code>가 그 함수에서 돌아온다(<a href="functions.html">함수</a>). 실패할 수 있는 변환은 첫 <code>Err</code>에서 멈추는 <code>try_map</code>, 찾기는 <code>find</code>, 검사는 <code>all</code>·<code>any</code>, 누적은 <code>fold</code>를 쓴다. <code>while</code>은 없다.</p>
<div class="aside">
<p><strong>누적과 재귀의 비용.</strong> 리스트와 맵은 불변이지만 사본이 원본과 구조를 공유하므로, <code>fold</code>로 <code>acc + [x]</code>·<code>[x] + acc</code>나 <code>put(acc, k, v)</code>를 쌓는 것과 <code>[x, ...rest]</code>·<code>xs[1..]</code>로 꼬리를 떼는 재귀는 모두 선형이다(2만 개에 수십 ms). 두 리스트를 이으면 짧은 쪽을 긴 쪽에 붙이므로 비용은 짧은 쪽의 길이에 비례한다. 문자열을 뒤에 붙여 쌓는 것(<code>acc + s</code>, <code>"${acc}…"</code>)과 <code>s[1..]</code>로 문자열의 앞을 떼는 재귀도 선형이다. 뒤에 붙이기의 비용은 붙이는 만큼이고, 문자열에 무엇이 들었는지(ASCII, 한글, UTF-8이 아닌 바이트, 조각 사이에 걸쳐 온 글자)와 누가 쥐었는지에 달리지 않는다. 쌓는 문자열이 상태 맵이나 리스트의 한 자리, atom의 값이어도 같다(<code>{text: st.text + s, n: st.n + 1}</code>, <code>put(st, "text", st.text + s)</code>): 다른 값이 함께 쥔 긴 문자열에 덧붙이면 복사하지 않고 조각만 적어 두었다가 처음 읽을 때 한 번 편다. 걸음마다 길이를 묻거나(<code>len</code>·<code>byte_len</code>은 쌓은 문자열을 다시 읽지 않고 안다) 끝을 잘라 내고 붙여도 같다(<code>trim_right(acc, ",") + s</code>, <code>acc[..len(acc) - 1] + s</code>). 선형이 아닌 꼴은 다섯이다. 문자열을 앞에 붙여 쌓는 것(<code>s + acc</code>)은 매번 전체를 복사한다: 조각을 리스트에 모아 <code>join</code>한다. 방금 덧붙인 긴 문자열을, 덧붙이기 전의 문자열을 쥔 값이 아직 쓰이는 동안 걸음마다 읽는 것(<code>t = st.text + s</code> 다음 줄의 <code>ends_with(t, "\n")</code>)도 걸음마다 전체를 복사한다: 덧붙일 조각이나 덧붙이기 전의 문자열을 읽거나(<code>ends_with(st.text, "\n")</code>), 상태를 패턴으로 풀어 받는다(<code>fn step({text, n}, x)</code>). 한 문자열에서 두 갈래로 덧붙이면(<code>{out: st.out + row, log: st.out + "!"}</code>) 둘째 갈래는 복사한다. 앞을 뗀 문자열에 덧붙이는 것(<code>acc[1..] + s</code>)도 남은 부분을 복사한다(크기가 정해진 창이면 창만큼이다). 덜 끝난 글자(여러 바이트 글자의 앞 바이트만 온 것)로 끝나는 문자열은 덧붙이기만 선형이다. 그런 문자열을 걸음마다 읽거나 자르면 걸음마다 전체를 복사한다: 글자가 다 온 뒤에 읽고 자른다. 자세한 것은 <a href="../../vm/internals.html#collections">컬렉션의 내부</a>.</p>
</div>

## 경계 사례와 에러 {#edges}

`for`는 값이 없다. 식이 올 자리에 쓰면 E0110이고, 리스트는 `map`으로 만든다.

```fung run exit=2 error=E0110
squares = for x in 1..=3: x * x ;;
print(squares)
```

값으로 쓰이는 블록이 `for`로 끝나면 E0224다. 함수의 본문은 그 함수의 값이다.

```fung run exit=2 error=E0224
fn show_all(xs):
  for x in xs: print(x) ;;
;;
show_all(["a", "b"])
```

본문이 낸 값은 버려진다. 계산만 하는 본문은 E0234다.

```fung run exit=2 error=E0234
for x in 1..=3: x * x ;;
```

`for`의 본문은 `each`에 넘길 함수의 본문이다. 그래서 본문에서 `return`으로 바깥 함수에서 빠져나갈 수 없다(E0211; `find`·`any`·`fold`를 쓴다).

```fung run exit=2 error=E0211
fn first_big(xs):
  for x in xs:
    if x > 2: return x ;;
  ;;
  nil
;;
print(first_big([1, 3]))
```

순회 대상은 리스트·범위·받는 끝이다. 맵은 `pairs`, 문자열은 `chars`로 먼저 바꾼다.

```fung run exit=2 error=E0403
m = {a: 1}
for (k, v) in pairs(m): print(k, v) ;;
for ch in "ab": print(ch) ;;
```
