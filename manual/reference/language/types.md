---
description: 매개변수와 반환의 타입 표기와 그 검사.
lede: 매개변수와 반환의 타입 표기와 그 검사.
---
# 타입 표기

```fung run
type shape = Circle | Rect  # 별칭: 같은 모듈 안에서만

fn area(s: shape) -> num = match s:
  Circle(r)  => 3 * r * r
  Rect(w, h) => w * h
;;
fn find_user(id: int) -> map | nil = id == 1 then {name: "ann"} else nil
fn load(p: str) -> Ok | Err = p == "" then Err("empty path") else Ok(p)

print(area(Circle(2)), area(Rect(2, 3)))
print(find_user(1), find_user(2))
print(load("a.txt"), load(""))
```

<ul>
  <li>타입 이름: <code>int</code> <code>float</code> <code>num</code>(int 또는 float) <code>str</code> <code>bool</code> <code>nil</code> <code>sym</code> <code>dur</code> <code>time</code> <code>list</code> <code>map</code> <code>tuple</code> <code>range</code> <code>fn</code> <code>module</code> <code>task</code> <code>scope</code> <code>sender</code> <code>receiver</code> <code>atom</code> <code>file</code>, 그리고 태그 이름. 아무 값이나 받는 자리에는 표기를 적지 않는다: "아무 타입"을 뜻하는 이름은 없다(<code>x: any</code>는 다른 모르는 이름처럼 E0212). 태그 이름은 인자 없는 태그(심볼)도 받으므로 열거형을 쓸 수 있다: <code>type color = Red | Green | Blue</code>, <code>fn hex(c: color)</code>. 그래도 <code>type_of(Red)</code>는 <code>'sym</code>이다.</li>
  <li><code>|</code>로 유니온을 만든다. 원소 타입은 적지 않는다: 검사하지 않는 표기는 두지 않으므로 <code>list[int]</code>는 컴파일 에러 E0130이고 <code>list</code>라고 쓴다.</li>
  <li>인자와 반환 타입에만 쓴다. 맞지 않으면 에러다(인자는 E0403, 반환값은 E0404). 검사는 호출과 반환 때 하지만, 값이 리터럴이라 소스에 드러나면 컴파일 때 같은 번호와 문구로 잡는다: 매개변수의 기본값, 돌려주는 리터럴(본문의 끝, <code>return</code>의 값), 대상이 정해진 호출(<a href="functions.html">함수</a>)의 리터럴 인자(부분 적용 <code>repeat(_, "3")</code>에 적은 인자도). 그 자리나 그 자리의 가지 끝(<code>if</code>·<code>match</code>·<code>then … else</code>의 가지, <code>~</code>·<code>~!</code>·<code>and</code>·<code>or</code>의 오른쪽)에 쓴 리터럴을 본다: <code>sleep(get(cfg, "wait") ~ 5)</code>는 <code>sleep(5)</code>처럼 E0403이고 <code>fn port(cfg) -&gt; int = get(cfg, "port") ~ "8080"</code>은 E0404다. 이름은 따라가지 않는다: 리터럴이 묶인 이름(<code>count = "4"</code> 뒤의 <code>twice(count)</code>)은 다른 이름처럼 부를 때 검사한다(<a href="conditions.html">조건</a>의 "리터럴"). 별칭과 유니온을 풀어 판정하고, 태그 이름은 그 태그의 값과 심볼을 받는다. 호출 결과나 계산한 값이 묶인 이름, 매개변수는 부를 때 검사한다. 변수에는 쓰지 않는다. <code>...rest</code>는 늘 리스트라 <code>list</code>만 적을 수 있다(다른 타입은 E0228).</li>
  <li><code>type</code> 별칭은 파일의 최상위에만 둔다(블록 안은 E0219).</li>
  <li>타입 이름은 값 이름과 다른 이름 공간이다. <code>list = [1]</code>이라는 변수가 있어도 <code>x: list</code>는 타입이다.</li>
  <li>별칭 이름은 소문자이고(대문자는 태그), 위의 타입 이름은 별칭으로 쓸 수 없다(<code>type int = str</code>은 E0222).</li>
</ul>

## 경계 사례와 에러 {#edges}

표기한 타입이 아니면 그 값을 넘긴 호출에서 멈춘다. 에러의 위치가 그 호출이고, `note:` 줄이 어느 함수의 매개변수인지와 선언이 있는 줄을 알려 준다(내장 함수면 함수 이름만). 꼬리 호출이어도 같다. 패턴으로 적은 매개변수에 맞지 않는 인자(E0602)도 같은 자리에서 같은 꼴로 알린다([함수](functions.html#edges)).

```fung run exit=1 error=E0403
fn twice(n: int) -> int = n * 2
count = str(4)
print(twice(4))
print(twice(count))
```

그 자리에 쓴 리터럴은 소스만 보아도 타입이 드러나므로 실행하기 전에 같은 에러다. 기본값, 돌려주는 리터럴, 가지 끝에 쓴 리터럴(`twice(n ~ "4")`)도 같다. 리터럴이 묶인 이름은 따라가지 않는다: 그 줄이 실행될 때 같은 에러다.

```fung run exit=1 error=E0403
fn twice(n: int) -> int = n * 2
count = "4"
print("ran")
print(twice(count))
```

```fung run exit=2 error=E0403
fn twice(n: int) -> int = n * 2
print("ran")
print(twice("4"))
```

```fung run exit=2 error=E0404
fn port(name) -> int = name == "db" then 5432 else "none"
print(port("db"))
```

아무 값이나 받는 매개변수는 표기를 적지 않는다. `any`는 타입 이름이 아니다.

```fung run exit=2 error=E0212
fn show(v: any) = "<${v}>"
print(show(1), show("a"))
```

```fung run
fn show(v) = "<${v}>"
print(show(1), show("a"))
```

`~`의 오른쪽도 가지 끝이다. 기본값이 그 자리에 쓴 리터럴이므로, 키가 있는 설정으로만 돌려 보아도 실행하기 전에 멈춘다.

```fung run exit=2 error=E0403
cfg = {wait: 10ms}
print("ran")
sleep(get(cfg, "wait") ~ 5)
```

부분 적용에 적은 인자도 그 자리에 쓴 리터럴이다(`x => repeat(x, "3")`과 같은 에러).

```fung run exit=2 error=E0403
names = []
print(map(names, repeat(_, "3")))
```

원소 타입은 적지 않는다. 런타임이 바깥 타입만 검사하므로 적어도 지켜지지 않기 때문이다.

```fung run exit=2 error=E0130
fn total(xs: list) -> int = sum(xs)
print(total([1, 2]))
fn names(xs: list[str]) = xs
```

반환 타입이 맞지 않으면 반환하는 자리에서 멈춘다.

```fung run exit=1 error=E0404
fn half(n: int) -> int = n / 2
print(half(4))
```
