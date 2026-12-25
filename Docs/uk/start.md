# Початок роботи

Від порожнього комп'ютера до застосунку, який відкривається в браузері за власним іменем.

Інтерфейс програми англійський, тому назви кнопок і полів тут наведено так, як ви їх побачите на екрані.

## Що потрібно

- Linux на x86_64: Debian 12, Ubuntu 22.04, Mint 21, Fedora або новіші.
- Процесор з віртуалізацією, увімкненою в BIOS чи UEFI. Якщо вона є, `ls /dev/kvm` покаже файл.
- Достатньо пам'яті й місця для кластера. Типово це 8 процесорів, 16 ГБ пам'яті та диск на 30 ГБ; якщо у вас менше,
  зменште їх у налаштуваннях. Щоб просто спробувати, вистачить 2 процесорів і 4 ГБ.

`mkctl` складається з одного файлу. Для роботи він запускає інші програми:

| Програма | Для чого | Пакет у Debian та Ubuntu |
|---|---|---|
| `minikube`, `kubectl` | для всього | `mkctl install` завантажить обидві |
| `curl` | щоб їх завантажити | `curl` |
| libvirt і KVM | типовий драйвер `kvm2` | `libvirt-daemon-system`, `libvirt-clients`, `qemu-system-x86` |
| NetworkManager і dnsmasq | [DNS комп'ютера](dns.md) | `network-manager`, `dnsmasq-base` |
| `growpart`, `e2fsck`, `resize2fs` | [збільшення диска VM](cluster.md#збільшити-диск) | `cloud-guest-utils`, `e2fsprogs` |
| Docker | копіювання локальних образів у кластер; необов'язково | пакети самого Docker |

Для `kvm2` ваш користувач має бути в групі `libvirt`. Після цієї команди вийдіть із системи та зайдіть знову:

```sh
sudo usermod -aG libvirt "$USER"
```

Інші [драйвери](settings.md#cluster) теж працюють, але `mkctl` перевірено саме з `kvm2`, і лише з ним можна збільшити диск.

## Встановлення

Завантажте пакет зі сторінки [Releases](https://github.com/redacid/minikube-gui/releases). Релізи з назвою "VM image" — це
інше: [образи для кластера](minikube-iso.md).

```sh
sudo apt install ./mkctl_*_amd64.deb      # Debian, Ubuntu, Mint
```

```sh
sudo dnf install ./mkctl-*.x86_64.rpm     # Fedora
```

Для інших систем є `tar.gz` із самою програмою: покладіть `mkctl` у теку з `PATH`. Контрольні суми всіх файлів — у
`SHA256SUMS`:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

Потім встановіть `kubectl` і `minikube`, якщо їх ще немає:

```sh
mkctl install
```

Вони потраплять у `/usr/local/bin`, для цього потрібен ваш пароль. Як вибрати версії та теку, описано в розділі
[kubectl і minikube](tools.md).

## Перший кластер

**У вікні:**

1. Відкрийте **mkctl** з меню програм або виконайте `mkctl gui`.
2. На сторінці **Settings** перегляньте вкладки **Cluster** і **Resources**. Якщо щось змінили, натисніть **Save**.
3. На сторінці **Cluster** натисніть **Deploy new cluster**. Виведення з'явиться внизу.

**У текстовому інтерфейсі:**

1. Виконайте `mkctl tui`.
2. `Tab` відкриває налаштування. `PgDn` — наступна вкладка, `Enter` — змінити, `s` — зберегти, `Tab` — назад.
3. Виберіть **Deploy new cluster** стрілками й натисніть `Enter`.

**У командному рядку**, зі збереженими налаштуваннями або з типовими, якщо ви нічого не зберігали:

```sh
mkctl deploy
```

Коли VM запуститься, програма попросить ваш пароль. Він потрібен для останнього кроку — [DNS комп'ютера](dns.md).

Перший раз це триває кілька хвилин, бо minikube завантажує образ VM і Kubernetes. Якщо якийсь крок не вдався, дивіться
[Якщо створення зупинилося на півдорозі](cluster.md#якщо-створення-зупинилося-на-півдорозі).

Тепер `kubectl` працює з цим кластером:

```sh
kubectl get nodes
```

## Перший застосунок

Приклад використовує три речі, які налаштував `mkctl`: клас сховища, ingress і DNS. Збережіть його як `hello.yaml`:

```yaml
apiVersion: v1
kind: PersistentVolumeClaim
metadata: {name: hello}
spec:
  storageClassName: efs-sc
  accessModes: [ReadWriteOnce]
  resources: {requests: {storage: 1Gi}}
---
apiVersion: apps/v1
kind: Deployment
metadata: {name: hello}
spec:
  selector: {matchLabels: {app: hello}}
  template:
    metadata: {labels: {app: hello}}
    spec:
      initContainers:
        - name: page
          image: nginx:1.29
          command: [sh, -c, "echo 'Hello from the cluster' > /data/index.html"]
          volumeMounts: [{name: data, mountPath: /data}]
      containers:
        - name: web
          image: nginx:1.29
          ports: [{containerPort: 80}]
          volumeMounts: [{name: data, mountPath: /usr/share/nginx/html}]
      volumes:
        - name: data
          persistentVolumeClaim: {claimName: hello}
---
apiVersion: v1
kind: Service
metadata: {name: hello}
spec:
  selector: {app: hello}
  ports: [{port: 80}]
---
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata: {name: hello}
spec:
  ingressClassName: nginx
  rules:
    - host: hello.minikube
      http:
        paths:
          - path: /
            pathType: Prefix
            backend: {service: {name: hello, port: {number: 80}}}
```

Створіть його й дочекайтеся готовності:

```sh
kubectl apply -f hello.yaml
```

```sh
kubectl rollout status deployment/hello
```

Ім'я запрацює протягом хвилини, коли ingress отримає адресу. Відкрийте <http://hello.minikube> або виконайте:

```sh
curl http://hello.minikube
```

Будь-яке інше ім'я в домені `.minikube` запрацює так само, щойно його вкаже якийсь Ingress. На сторінці **Cluster** і в
`mkctl status` тепер видно цей ingress і том.

Видаліть приклад:

```sh
kubectl delete -f hello.yaml
```

## Щодня

```sh
mkctl stop       # звільняє процесор і пам'ять
mkctl start      # повертає кластер
mkctl destroy    # видаляє кластер і все, що в ньому є
```

**Не кожен том переживає зупинку.** З драйверами, що запускають VM, томи `gp3` втрачаються, коли кластер зупиняється, а томи
`efs-sc` лишаються. Докладніше: [Які томи переживають перезапуск](components.md#які-томи-переживають-перезапуск).

## Оновити та видалити mkctl

Щоб оновити, встановіть пакет нової версії поверх старої. Налаштування й кластери лишаються.

Перш ніж видаляти `mkctl`, поверніть комп'ютеру його власний DNS і видаліть кластер, якщо він більше не потрібен:

```sh
mkctl dns restore
```

```sh
mkctl destroy
```

```sh
sudo apt remove mkctl     # Fedora: sudo dnf remove mkctl
```

Ваші налаштування лишаться в `~/.config/mkctl`. Усе інше перелічено в розділі
[Що mkctl змінює на комп'ютері](troubleshooting.md#що-mkctl-змінює-на-компютері).
