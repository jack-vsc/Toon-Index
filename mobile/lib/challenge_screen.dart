import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';

import 'api.dart';

/// A site's "are you a robot" check, done in the PC's browser: the check's cookie only counts for the
/// browser that passed it. The page arrives as a picture, renewed every moment, and each tap on it is a
/// click there; holding the finger holds the mouse button ("press and hold").
class ChallengeScreen extends StatefulWidget {
  const ChallengeScreen({super.key, required this.api, required this.id, required this.site, this.kind = 'robot'});

  final Api api;
  final String id;
  final String site;

  /// 'robot' ("are you a robot") or 'login' (the site wants the account: typing is shown).
  final String kind;

  @override
  State<ChallengeScreen> createState() => _ChallengeScreenState();
}

class _ChallengeScreenState extends State<ChallengeScreen> {
  final _image = GlobalKey();
  Uint8List? _frame;
  String? _error;
  bool _done = false;
  bool _busy = false;
  Timer? _timer;
  final _text = TextEditingController();
  bool _hidden = true;

  @override
  void initState() {
    super.initState();
    _load();
    _timer = Timer.periodic(const Duration(milliseconds: 800), (_) => _load());
  }

  @override
  void dispose() {
    _timer?.cancel();
    _text.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    if (_busy || _done) return;
    _busy = true;
    try {
      final frame = await widget.api.challengeFrame(widget.id);
      if (mounted) setState(() => (_frame = frame, _error = null));
    } on ApiException catch (e) {
      // The PC answers that the check is over once the site lets the browser in.
      if (e.message.contains('terminou')) {
        _timer?.cancel();
        if (mounted) setState(() => _done = true);
      } else if (mounted) {
        setState(() => _error = e.message);
      }
    } catch (e) {
      if (mounted) setState(() => _error = '$e');
    } finally {
      _busy = false;
    }
  }

  Future<void> _press(Offset at, String action) async {
    final size = _image.currentContext?.size;
    if (size == null || size.isEmpty) return;
    try {
      await widget.api.challengePress(widget.id, at.dx / size.width, at.dy / size.height, action);
    } on ApiException catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
    // The page changes right after a click: show it without waiting for the next round.
    unawaited(Future.delayed(const Duration(milliseconds: 300), _load));
  }

  /// Sends what was typed to the field tapped on the page; `enter` also presses Enter.
  Future<void> _send({bool enter = false}) async {
    final text = _text.text + (enter ? '\n' : '');
    if (text.isEmpty) return;
    try {
      await widget.api.challengeType(widget.id, text);
      _text.clear();
    } on ApiException catch (e) {
      if (mounted) setState(() => _error = e.message);
    }
    unawaited(Future.delayed(const Duration(milliseconds: 400), _load));
  }

  @override
  Widget build(BuildContext context) {
    final login = widget.kind == 'login';
    return Scaffold(
      appBar: AppBar(
          title: Text('${login ? 'Login' : 'Verificação'}${widget.site.isEmpty ? '' : ' · ${widget.site}'}')),
      body: _done
          ? Center(
              child: Padding(
                padding: const EdgeInsets.all(32),
                child: Column(mainAxisSize: MainAxisSize.min, children: [
                  Icon(Icons.check_circle, size: 56, color: Theme.of(context).colorScheme.primary),
                  const SizedBox(height: 16),
                  Text(login ? 'Login feito. O PC continua de onde parou.' : 'Verificação concluída. O PC continua de onde parou.',
                      textAlign: TextAlign.center),
                  const SizedBox(height: 20),
                  FilledButton(onPressed: () => Navigator.pop(context), child: const Text('Voltar')),
                ]),
              ),
            )
          : Column(children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 12, 16, 8),
                child: Text(login
                    ? 'Esta é a página de login aberta no PC. Toque no campo (e-mail, senha), digite abaixo e envie; Enter confirma.'
                    : 'Esta é a página aberta no PC. Toque nela como faria no navegador; segure o dedo quando o site pedir para pressionar e segurar.'),
              ),
              if (login)
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
                  child: Row(children: [
                    Expanded(
                      child: TextField(
                        controller: _text,
                        obscureText: _hidden,
                        autocorrect: false,
                        enableSuggestions: false,
                        decoration: InputDecoration(
                          hintText: 'Texto para o campo tocado',
                          isDense: true,
                          suffixIcon: IconButton(
                            icon: Icon(_hidden ? Icons.visibility : Icons.visibility_off),
                            onPressed: () => setState(() => _hidden = !_hidden),
                          ),
                        ),
                        onSubmitted: (_) => _send(),
                      ),
                    ),
                    const SizedBox(width: 8),
                    IconButton(tooltip: 'Enviar', icon: const Icon(Icons.send), onPressed: _send),
                    IconButton(tooltip: 'Enter', icon: const Icon(Icons.keyboard_return), onPressed: () => _send(enter: true)),
                  ]),
                ),
              if (_error != null)
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 16),
                  child: Text(_error!, style: TextStyle(color: Theme.of(context).colorScheme.error)),
                ),
              Expanded(
                child: _frame == null
                    ? const Center(child: CircularProgressIndicator())
                    : Center(
                        child: GestureDetector(
                          onTapUp: (d) => _press(d.localPosition, 'tap'),
                          onLongPressStart: (d) => _press(d.localPosition, 'down'),
                          onLongPressEnd: (d) => _press(d.localPosition, 'up'),
                          child: Image.memory(_frame!, key: _image, gaplessPlayback: true, fit: BoxFit.contain),
                        ),
                      ),
              ),
            ]),
    );
  }
}
