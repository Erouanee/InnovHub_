#!/usr/bin/env python3
"""Moteur de reformulation pour Dictée locale, piloté en JSON Lines.

L'app ne charge pas de modèle de langue elle-même : whisper.cpp et llama.cpp
embarquent chacun leur copie de ggml et leurs symboles entrent en conflit à
l'édition de liens. Elle lance donc ce script, lui parle sur stdin et lit ses
réponses sur stdout. Aucun socket, aucun réseau.

    app → sidecar   {"id":1,"profile":"medical","instructions":"…","text":"…"}
    sidecar → app   {"id":1,"text":"…"}
    sidecar → app   {"id":1,"error":"…"}

Le sidecar annonce `{"ready":true}` quand son modèle est chargé ; l'app attend
cette ligne pendant `llm.startup_timeout_ms`.

Règles de confidentialité, non négociables :

- rien n'est écrit sur disque ;
- stdout ne porte QUE des lignes de protocole (un print égaré casse l'app) ;
- stderr peut contenir du texte dicté, donc l'app le ferme par défaut.

Installation du moteur par défaut (Apple Silicon) :

    pip install mlx-lm

Puis dans settings.json :

    "llm": {
      "enabled": true,
      "command": "/usr/bin/python3",
      "args": ["/chemin/vers/scripts/llm-sidecar.py", "--model", "{model}"],
      "model": "mlx-community/Qwen2.5-3B-Instruct-4bit"
    }

Pour vérifier la plomberie sans modèle, remplacer `--model …` par `--echo` :
le sidecar renvoie alors le texte inchangé. La reformulation sera sans effet,
mais toute la chaîne (protocole, délais, vérification de fidélité) est exercée.
"""

from __future__ import annotations

import argparse
import json
import sys

# Marge de génération : une reformulation ne doit pas être plus longue que la
# dictée. Au-delà, c'est que le modèle part en digression — la vérification de
# fidélité la rejetterait de toute façon.
TOKENS_PER_WORD = 3
MIN_TOKENS = 64


def emit(payload: dict) -> None:
    """Écrit une ligne de protocole. Seule fonction autorisée à parler sur stdout."""
    json.dump(payload, sys.stdout, ensure_ascii=False)
    sys.stdout.write("\n")
    sys.stdout.flush()


class EchoBackend:
    """Renvoie le texte tel quel : sert à tester le protocole sans modèle."""

    def generate(self, instructions: str, text: str) -> str:
        return text


class MlxBackend:
    """mlx-lm, natif Apple Silicon, modèle chargé une fois pour toutes."""

    def __init__(self, model_id: str) -> None:
        from mlx_lm import load

        self.model, self.tokenizer = load(model_id)
        self._generate = self._resolve_generate()

    @staticmethod
    def _resolve_generate():
        # L'API de mlx-lm a bougé plusieurs fois : on s'adapte à ce qui existe
        # plutôt que d'imposer une version.
        from mlx_lm import generate

        try:
            from mlx_lm.sample_utils import make_sampler

            sampler = make_sampler(temp=0.0)
        except Exception:
            sampler = None

        def run(model, tokenizer, prompt: str, max_tokens: int) -> str:
            kwargs = {"max_tokens": max_tokens, "verbose": False}
            if sampler is not None:
                kwargs["sampler"] = sampler
            return generate(model, tokenizer, prompt=prompt, **kwargs)

        return run

    def generate(self, instructions: str, text: str) -> str:
        messages = [
            {"role": "system", "content": instructions},
            {"role": "user", "content": text},
        ]
        prompt = self.tokenizer.apply_chat_template(
            messages, add_generation_prompt=True, tokenize=False
        )
        budget = max(MIN_TOKENS, len(text.split()) * TOKENS_PER_WORD)
        return self._generate(self.model, self.tokenizer, prompt, budget)


def clean(answer: str) -> str:
    """Retire ce qu'un modèle bavard ajoute malgré la consigne."""
    answer = answer.strip()
    # Certains modèles encadrent leur réponse de guillemets ou de ```.
    if answer.startswith("```"):
        parts = answer.split("```")
        answer = parts[1] if len(parts) > 1 else answer.strip("`")
        answer = answer.strip()
        if "\n" in answer and " " not in answer.split("\n", 1)[0]:
            answer = answer.split("\n", 1)[1]
    for quote in ('"', "«", "“"):
        if answer.startswith(quote):
            answer = answer[len(quote) :].lstrip()
    for quote in ('"', "»", "”"):
        if answer.endswith(quote):
            answer = answer[: -len(quote)].rstrip()
    return answer.strip()


def serve(backend) -> None:
    emit({"ready": True})
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            request = json.loads(line)
        except json.JSONDecodeError:
            emit({"error": "requête illisible"})
            continue
        request_id = request.get("id")
        try:
            answer = backend.generate(
                request.get("instructions", ""), request.get("text", "")
            )
            emit({"id": request_id, "text": clean(answer)})
        except Exception as e:
            # Le message d'exception peut citer le texte dicté : on ne renvoie
            # que le type de l'erreur.
            emit({"id": request_id, "error": type(e).__name__})


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", help="identifiant ou chemin du modèle mlx-lm")
    parser.add_argument(
        "--echo",
        action="store_true",
        help="renvoyer le texte inchangé, pour tester le protocole sans modèle",
    )
    args = parser.parse_args()

    if args.echo:
        serve(EchoBackend())
        return 0
    if not args.model:
        emit({"error": "--model ou --echo est requis"})
        return 2
    try:
        backend = MlxBackend(args.model)
    except ImportError:
        emit({"error": "mlx-lm absent : pip install mlx-lm"})
        return 2
    except Exception as e:
        emit({"error": f"chargement du modèle impossible : {type(e).__name__}"})
        return 2
    serve(backend)
    return 0


if __name__ == "__main__":
    sys.exit(main())
