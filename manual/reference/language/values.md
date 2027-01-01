---
description: 값의 종류와 그 성질, 문자열·리스트·맵·튜플·태그·범위.
lede: 값의 종류와 그 성질, 문자열·리스트·맵·튜플·태그·범위.
---
# 값과 타입

<table>
  <thead><tr><th>타입</th><th>예</th><th>설명</th></tr></thead>
  <tbody>
    <tr><td><code>int</code></td><td><code>42</code></td><td>64비트 정수. 넘치면 에러.</td></tr>
    <tr><td><code>float</code></td><td><code>3.14</code></td><td>64비트 실수. <code>NaN</code>·<code>Inf</code>가 되면 에러.</td></tr>
    <tr><td><code>str</code></td><td><code>"a"</code></td><td>불변 바이트 열, UTF-8로 읽는 글자 단위 인덱스.</td></tr>
    <tr><td><code>bool</code></td><td><code>true</code></td><td>조건 자리에는 bool만 온다.</td></tr>
    <tr><td><code>nil</code></td><td><code>nil</code></td><td>"없음"이라는 정상 값. 견주고(<code>==</code>·<code>!=</code>·<code>in</code>·패턴), 기본값을 주고(<code>~</code>), 찍고, 컬렉션에 담을 수 있다. 에러인 것: 산술, 순서 비교, 인덱스·필드, <code>!</code>·<code>?</code>·<code>~!</code>, 보간.</td></tr>
    <tr><td><code>sym</code></td><td><code>'ok</code></td><td>이름만 있는 값.</td></tr>
    <tr><td><code>dur</code></td><td><code>1h30m</code></td><td>기간. 기간끼리 <code>+ -</code>와 <code>/ // %</code>, 숫자와 <code>* /</code>, 순서 비교. 범위는 ±<code>2562047h47m16.854775807s</code>(약 292년)로 양쪽이 같고, 넘으면 E0503.</td></tr>
    <tr><td><code>time</code></td><td><code>time.now()</code></td><td>시각. 리터럴 없음. <code>± dur</code>, <code>time - time</code>은 기간, 순서 비교. 출력은 ISO 8601.</td></tr>
    <tr><td><code>list</code></td><td><code>[1, 2]</code></td><td>순서 있는 목록.</td></tr>
    <tr><td><code>map</code></td><td><code>{a: 1}</code></td><td>키는 항상 문자열. 넣은 순서를 지킨다.</td></tr>
    <tr><td><code>tuple</code></td><td><code>(1, "a")</code></td><td>고정 개수. 원소는 패턴으로만 꺼낸다. 하나짜리는 <code>(x,)</code>. 튜플에 되는 것은 패턴과 <code>==</code>·<code>&lt;</code> 등의 비교뿐이다: 색인(<code>t[0]</code>은 E0509)도 <code>len</code>도 <code>map</code>·<code>for</code>도 받지 않는다(E0403)(여러 값을 훑으려면 리스트).</td></tr>
    <tr><td>태그</td><td><code>Ok(1)</code> <code>Circle(3)</code></td><td>이름 + 인자. 타입 이름은 태그 이름 자체.</td></tr>
    <tr><td><code>range</code></td><td><code>0..10</code> <code>0..=10</code></td><td>게으른 정수 범위. 리스트를 미리 만들지 않는다. 함수의 입력(<code>map</code>·<code>len</code>·<code>flatten</code>·<code>sum</code> 등)으로만 리스트처럼 쓰이고, 연산자 자리(<code>+</code>, 인덱스, <code>==</code>로 리스트와 비교)에서는 리스트가 아니다.</td></tr>
    <tr><td><code>fn</code></td><td><code>x =&gt; x</code></td><td>함수. 내장 함수도 같은 타입.</td></tr>
    <tr><td><code>module</code></td><td><code>fs</code></td><td>모듈의 공개 이름들로 된 불변 레코드.</td></tr>
    <tr><td><code>file</code></td><td><code>fs.open(p)!</code></td><td>열린 파일 핸들. 상태가 있는 자원.</td></tr>
    <tr><td><code>task</code> <code>scope</code> <code>sender</code> <code>receiver</code> <code>atom</code></td><td><code>scope(s =&gt; spawn(s, f))</code>, <code>(tx, rx) = channel()</code></td><td>동시성 값(<a href="../prelude/concurrency.html">내장 함수</a>). 채널은 보내는 끝과 받는 끝 두 값으로 다룬다. atom은 값을 보이지 않고 <code>&lt;atom&gt;</code>으로 찍힌다(<code>deref</code>로 읽는다).</td></tr>
  </tbody>
</table>
<p><code>type_of(x)</code>가 위 타입 이름을 심볼로 돌려준다: <code>type_of(1) == 'int</code>, <code>type_of(Circle(3)) == Circle</code>, <code>type_of('red) == 'sym</code>.</p>
<h3>실수</h3>
<ul>
  <li>실수는 늘 소수점이나 지수가 붙어 찍혀 정수와 구별된다(<code>1.0</code>). 절댓값이 10<sup>21</sup> 이상이거나 10<sup>-4</sup>보다 작으면 지수로 쓴다(<code>1e21</code>, <code>9e-5</code>), 그 사이는 소수다(<code>100000000000000000000.0</code>, <code>0.0001</code>). 자릿수는 같은 실수로 되읽히는 가장 짧은 것이다(<code>0.1 + 0.2</code>는 <code>0.30000000000000004</code>).</li>
  <li><code>-0.0</code>은 <code>-0.0</code>으로 찍히지만 <code>0.0 == -0.0</code>이고, 같은 값이므로 <code>unique([0.0, -0.0])</code>은 <code>[0.0]</code>이다.</li>
  <li><code>//</code>·<code>%</code>는 실수에도 쓴다. 피연산자 하나가 실수면 결과도 실수다: <code>7.5 // 2 == 3.0</code>, <code>7 % 2.0 == 1.0</code>.</li>
  <li>숫자는 int와 float를 넘어 값으로 같으므로, <code>match</code>의 리터럴 패턴 <code>1.0</code>은 <code>1</code>에도 맞고, <code>2.0 in 0..3</code>은 <code>true</code>다(<code>1.5 in 0..3</code>은 <code>false</code>).</li>
</ul>
<h3>맵</h3>
<ul>
  <li><code>{name: "a"}</code>는 <code>{"name": "a"}</code>의 축약이다. 식별자 모양이면 대소문자와 상관없이 축약된다(<code>{DB_HOST: h}</code>).</li>
  <li>값이 같은 이름의 변수면 키만 쓴다: <code>{name, port}</code>는 <code>{name: name, port: port}</code>. 대문자 키는 그런 변수가 없으므로 축약할 수 없다(<code>{HOME}</code>은 E0225).</li>
  <li>같은 키를 두 번 쓰면 컴파일 에러. 없는 키를 읽으면 런타임 에러이고, 기본값이 필요하면 <code>get(m, k) ~ d</code>를 쓴다.</li>
  <li>수정된 사본은 함수로 만든다: <code>put</code>, <code>merge</code>, <code>remove</code>.</li>
</ul>
<h3>비교와 동일성</h3>
<table>
  <thead><tr><th>타입</th><th><code>==</code></th><th><code>&lt;</code> 등</th></tr></thead>
  <tbody>
    <tr><td>int, float</td><td>값. 섞여도 숫자로 비교(<code>1 == 1.0</code>), 2<sup>53</sup>을 넘는 정수도 정확히</td><td>값</td></tr>
    <tr><td>str</td><td>내용(바이트)</td><td>바이트 순(UTF-8이면 코드 포인트 순과 같다)</td></tr>
    <tr><td>dur, time</td><td>값(time은 같은 순간이면 시간대 무관)</td><td>값</td></tr>
    <tr><td>list, tuple</td><td>원소가 차례로 같음</td><td>앞 원소부터 사전식</td></tr>
    <tr><td>map</td><td>키 집합과 값이 같음(순서 무시)</td><td>에러</td></tr>
    <tr><td>bool, nil, sym, 태그</td><td>값</td><td>에러</td></tr>
    <tr><td>range</td><td>같은 정수 열(<code>0..5 == 0..=4</code>, 빈 범위끼리는 같음). 출력은 쓴 모양 그대로</td><td>에러</td></tr>
    <tr><td>fn</td><td>에러 E0501(같음이 없다). 두 쪽이 다 함수를 품은 리스트·맵·튜플·태그도 에러</td><td>에러</td></tr>
    <tr><td>module, file, task, scope, sender, receiver, atom</td><td>같은 객체인가</td><td>에러</td></tr>
    <tr><td>타입이 다를 때</td><td><code>false</code>(같지 않다). 숫자끼리(int와 float)는 수로 견준다</td><td>에러</td></tr>
  </tbody>
</table>
<p><code>unique</code>와 <code>in</code>은 이 표의 <code>==</code>를, <code>sort</code>, <code>sort_by</code>, <code>min</code>, <code>max</code>는 <code>&lt;</code>를 따른다. 함수는 같음이 없으므로 해시도 없어 <code>unique</code>에 넣으면 E0501이다.</p>
<p><strong>타입이 다른 두 값은 같지 않다.</strong> <code>"8080" == 8080</code>, <code>'ok == "ok"</code>, <code>Ok(1) == 1</code>은 모두 <code>false</code>다. 리스트·튜플·맵·태그 안에서 맞붙어도, <code>in</code>도 같다(<code>[1, 'a] == [1, "a"]</code>는 <code>false</code>, <code>"1" in [1, 2]</code>는 <code>false</code>). 숫자끼리는 타입을 넘어 수로 견준다(<code>1 == 1.0</code>). JSON·파일·명령 출력·환경 변수에서 온 값은 늘 문자열이므로, <code>env("PORT") == 8080</code>이나 <code>back.kind == 'not_found</code>는 늘 거짓이다. 조건이 한 번도 참이 되지 않으면 두 값의 타입부터 본다. 수와는 한쪽을 바꿔서(<code>parse_int(s)!</code>, <code>str(n)</code>) 견주고, 심볼 자리에는 글을 쓴다(<code>back.kind == "not_found"</code>, <code>match back.kind: "ok" =&gt; …</code>): 바깥 글을 <code>sym(s)</code>로 바꾸면 이름 모양이 아닌 글에서 런타임 에러로 멈춘다(<a href="../prelude/convert.html#fn-sym"><code>sym</code></a>). 타입을 가리려면 <code>type_of</code>나 패턴을 쓴다: 리터럴 패턴(<code>'not_found =&gt;</code>, <code>1 =&gt;</code>)도 타입까지 본다.</p>
<p><strong>순서는 다르다.</strong> 문자열과 수 사이, 개수가 다른 두 튜플 사이에는 "어느 쪽이 작은가"의 답이 없으므로 <code>&lt;</code> 등은 에러다(E0501). 이 검사는 값과 상관없이 끝까지 간다: <code>[1, "a"] &lt; [2, 1]</code>은 첫 원소에서 답이 정해져도 둘째 쌍이 견줄 수 없으므로 에러이고, <code>sort</code>·<code>sort_by</code>·<code>min</code>·<code>max</code>는 시작하기 전에 모든 원소(<code>sort_by</code>는 키)의 모양이 하나로 합쳐져야 한다. 모양은 수·문자열·기간·시각이거나, 튜플이면 개수와 자리마다의 모양, 리스트면 자리마다의 모양이다(긴 리스트가 자리를 늘리고, 짧은 리스트는 없는 자리에 대해 아무 말도 하지 않는다). 그래서 <code>[[], [1, "a"], [2], [3, 0]]</code>은 어느 순서로 주어도 둘째 자리의 <code>"a"</code>와 <code>0</code>이 부딪쳐 에러이고, 정렬이 자료의 값이나 순서에 따라 되다 말다 하지 않는다. 길이가 다른 두 리스트는 짧은 쪽이 앞이다(<code>[1] &lt; [1, 2]</code>). 긴 쪽에만 있는 원소도 순서를 가진 값이어야 한다: <code>[1, nil] &lt; [2]</code>는 첫 원소에서 답이 정해지고 <code>nil</code>에는 짝이 없어도 에러다(<code>nil &lt; nil</code>이 에러이듯). 그래서 <code>a &lt; b</code>가 되는 것과 <code>sort([a, b])</code>가 되는 것이 같고, 에러인지가 상대 리스트의 길이에 달리지 않는다.</p>

## 경계 사례와 에러 {#edges}

맵의 키는 문자열이다. 다른 값을 키로 쓰면 어느 자리에서든(`m[k]`, `k in m`, `get`·`put`·`remove`, `group_by`의 키 함수) 바꾸라는 힌트와 함께 E0514로 멈춘다. 심볼 키(`m['a]`)면 힌트가 문자열로 쓰는 법을 보인다.

```fung run exit=1 error=E0514
print(group_by(["ab", "c"], s => "${len(s)}"))
print(group_by(["ab", "c"], s => len(s)))
```

타입이 다른 두 값은 같지 않다. 심볼과 문자열, 바깥에서 온 글과 수가 흔한 경우다. 수는 한쪽을 바꿔 견주고, 바깥에서 온 글은 글로 견준다.

```fung run
print('ok == 'ok, 1 == 1.0, nil == 'ok)
kind = "ok"
print("8080" == 8080, 'ok == kind, parse_int("8080")! == 8080, kind == "ok")
```

순서는 타입이 다르면 없다. 정렬은 시작하기 전에 모든 원소를 본다.

```fung run exit=1 error=E0501
print(sort([[2, "b"], [1, "a"]]))
print(sort([[1, "a"], [2, 2]]))
```

함수는 같음이 없다. 함수를 품은 값도 그렇다: 두 쪽이 다 함수를 품으면(리스트·맵·튜플·태그의 어느 깊이든) `==`·`!=`·`in`은 다른 원소의 값이나 맵의 순서와 상관없이 에러다. 한쪽에만 함수가 있으면 다른 값과 같지 않을 뿐이다.

```fung run exit=1 error=E0501
f = x => x
print([1, f] == [1, 2], f in [1, 2], f != nil)
print([1, f] == [2, f])
```

정수는 64비트이고 넘치면 에러다(조용히 감싸지 않는다).

```fung run exit=1 error=E0503
print(9223372036854775807)
print(9223372036854775807 + 1)
```
